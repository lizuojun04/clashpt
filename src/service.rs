use crate::{api::{Client, Endpoint}, config};
use anyhow::{Context, Result, bail, ensure};
use fs2::FileExt;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::{self, Write},
    net::{Ipv4Addr, TcpListener, TcpStream, UdpSocket},
    os::{fd::{AsRawFd, FromRawFd}, unix::{fs::OpenOptionsExt, process::CommandExt}},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

#[derive(Deserialize, Serialize)]
struct Profile {
    endpoint: Endpoint,
    generation: String,
    source: Source,
    core: String,
    port_override: Option<u16>,
}

#[derive(Clone, Deserialize, PartialEq, Serialize)]
enum Source {
    File { base: PathBuf, path: PathBuf },
    Subscription { url: String },
}

#[derive(Default, Deserialize, Serialize)]
struct Profiles {
    active: Option<String>,
    profiles: BTreeMap<String, Profile>,
}

impl Profiles {
    fn name(&self, name: Option<&str>) -> Result<String> {
        let name = name.or(self.active.as_deref()).unwrap_or("default").trim();
        ensure!(!name.is_empty() && !name.chars().any(char::is_control),
            "profile name must be nonempty and contain no control characters");
        Ok(name.to_owned())
    }

    fn get(&self, name: &str) -> Result<&Profile> {
        self.profiles.get(name).with_context(|| format!("profile {name:?} was not found"))
    }
}

#[derive(Serialize)]
pub struct ProfileInfo {
    pub name: String,
    pub source: &'static str,
    pub active: bool,
    pub running: bool,
    pub mixed_port: u16,
}

pub struct DeletedProfile {
    pub active: Option<String>,
    pub active_changed: bool,
}

impl DeletedProfile {
    pub fn message(&self, name: &str) -> String {
        let mut message = format!("Deleted profile {}", name.trim());
        if self.active_changed {
            match &self.active {
                Some(active) => message.push_str(&format!(" · Selected profile: {active}")),
                None => message.push_str(" · No selected profile"),
            }
        }
        message
    }
}

#[derive(Deserialize, Serialize)]
struct Process {
    pid: u32,
    start_time: String,
    boot_id: String,
}

#[derive(Clone)]
pub struct Service {
    dir: PathBuf,
    mihomo: PathBuf,
}

impl Service {
    pub fn new(dir: Option<PathBuf>, mihomo: PathBuf) -> Result<Self> {
        let dir = dir.or_else(|| {
            std::env::var_os("XDG_CONFIG_HOME").filter(|path| !path.is_empty())
                .map(PathBuf::from).filter(|path| path.is_absolute())
                .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
                .map(|path| path.join("clashpt"))
        }).context("set CLASHPT_DATA_DIR or HOME")?;
        config::private_dir(&dir)?;
        config::private_dir(&dir.join("core"))?;
        Ok(Self { dir: dir.canonicalize()?, mihomo })
    }

    fn lock(&self) -> Result<File> {
        // The lock inode also coordinates already-running clients during upgrades.
        let file = OpenOptions::new().create(true).truncate(false).read(true).write(true)
            .mode(0o600).custom_flags(libc::O_NOFOLLOW).open(self.dir.join("operation.lock"))?;
        FileExt::lock_exclusive(&file)?;
        Ok(file)
    }

    pub fn uninstall_runtime(&self) -> Result<()> {
        let _lock = self.lock()?;
        let profiles = self.profiles()?;
        for profile in profiles.profiles.values() {
            self.stop_locked(profile)?;
        }
        for profile in profiles.profiles.values() {
            remove_profile_dir(&self.dir, &profile.generation);
            remove_profile_dir(&self.dir.join("core"), &profile.core);
        }
        for name in ["profile.json", "validate.log", "mihomo.log", ".clashpt-runtime"] {
            match fs::remove_file(self.dir.join(name)) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e.into()),
                _ => {}
            }
        }
        Ok(())
    }

    fn profile_path(&self) -> PathBuf {
        self.dir.join("profile.json")
    }

    fn core_dir(&self, profile: &Profile) -> PathBuf {
        self.dir.join("core").join(&profile.core)
    }

    fn process_path(&self, profile: &Profile) -> PathBuf {
        self.core_dir(profile).join("process.json")
    }

    fn profiles(&self) -> Result<Profiles> {
        let mut profiles: Profiles = optional_json(&self.profile_path())?.unwrap_or_default();
        if profiles.profiles.is_empty() { return Ok(profiles); }
        let directory = self.socket_directory()?;
        let machine = fs::read("/etc/machine-id")?;
        for profile in profiles.profiles.values_mut() {
            ensure!(valid_directory(&profile.core) && valid_directory(&profile.generation),
                "invalid profile directory");
            profile.endpoint.socket = self.control_socket(&directory, &machine, &profile.core);
        }
        Ok(profiles)
    }

    pub fn endpoint(&self, name: Option<&str>) -> Result<(String, Endpoint)> {
        let profiles = self.profiles()?;
        let name = profiles.name(name)?;
        let endpoint = profiles.get(&name)?.endpoint.clone();
        Ok((name, endpoint))
    }

    pub fn list_profiles(&self) -> Result<Vec<ProfileInfo>> {
        let Profiles { active, profiles } = self.profiles()?;
        profiles.into_iter().map(|(name, profile)| {
            let selected = active.as_ref() == Some(&name);
            let running = self.running_process(&profile)?.is_some();
            let source = match profile.source {
                Source::File { .. } => "file",
                Source::Subscription { .. } => "subscription",
            };
            Ok(ProfileInfo { name, source, active: selected, running, mixed_port: profile.endpoint.mixed_port })
        }).collect()
    }

    fn config_path(&self, profile: &Profile) -> PathBuf {
        self.dir.join(&profile.generation).join("config.yaml")
    }

    fn command(&self, profile: &Profile) -> Result<Command> {
        let mut command = Command::new(&self.mihomo);
        let core_dir = self.core_dir(profile);
        let exe = std::env::current_exe()?;
        if let Some(prefix) = exe.parent().and_then(Path::parent) {
            let mut seed = prefix.join("share/clashpt/geodata");
            if !seed.is_dir() && prefix.ends_with("target") {
                seed = prefix.join("../data/geodata");
            }
            if seed.is_dir() {
                for name in ["geoip.metadb", "geoip.dat", "geosite.dat", "ASN.mmdb"] {
                    let dest = core_dir.join(name);
                    if dest.try_exists()? { continue; }
                    if name == "geoip.metadb" && (core_dir.join("Country.mmdb").try_exists()? ||
                        core_dir.join("geoip.db").try_exists()?) { continue; }
                    let mut file = tempfile::NamedTempFile::new_in(&core_dir)?;
                    io::copy(&mut File::open(seed.join(name))?, file.as_file_mut())?;
                    file.persist_noclobber(dest)?;
                }
            }
        }
        command.arg("-d").arg(core_dir).arg("-f").arg(self.config_path(profile));
        if let Source::File { base, .. } = &profile.source {
            command.env("SAFE_PATHS", base);
        } else {
            command.env_remove("SAFE_PATHS");
        }
        Ok(command)
    }

    pub fn import(&self, path: &Path, name: Option<&str>, port: Option<u16>) -> Result<(String, u16)> {
        let path = path.canonicalize().with_context(|| format!("resolve {}", path.display()))?;
        let base = path.parent().context("configuration has no parent directory")?.to_path_buf();
        let _lock = self.lock()?;
        let raw = config::local(&path)?;
        self.save(self.profiles()?, name, &raw, Source::File { base, path }, port)
    }

    pub fn subscribe(&self, url: String, name: Option<&str>, port: Option<u16>) -> Result<(String, u16)> {
        let _lock = self.lock()?;
        let profiles = self.profiles()?;
        let url = url.trim().to_owned();
        if let Some(port) = port {
            let name = Self::save_name(&profiles, name, &Source::Subscription { url: url.clone() })?;
            self.check_port(&profiles, &name, port)?;
        }
        let raw = config::download(&url)?;
        self.save(profiles, name, &raw, Source::Subscription { url }, port)
    }

    pub fn update(&self, name: Option<&str>) -> Result<(String, u16)> {
        let _lock = self.lock()?;
        let profiles = self.profiles()?;
        let name = profiles.name(name)?;
        let Source::Subscription { url } = &profiles.get(&name)?.source else {
            bail!("profile {name:?} was imported from a local file");
        };
        let url = url.clone();
        let raw = config::download(&url)?;
        self.save(profiles, Some(&name), &raw, Source::Subscription { url }, None)
    }

    pub fn export(&self, name: Option<&str>) -> Result<Vec<u8>> {
        let _lock = self.lock()?;
        let profiles = self.profiles()?;
        let profile = profiles.get(&profiles.name(name)?)?;
        config::local(&self.dir.join(&profile.generation).join("source.yaml"))
    }

    pub fn activate(&self, name: &str) -> Result<()> {
        let _lock = self.lock()?;
        let mut profiles = self.profiles()?;
        let name = profiles.name(Some(name))?;
        profiles.get(&name)?;
        if profiles.active.as_ref() == Some(&name) {
            return Ok(());
        }
        profiles.active = Some(name);
        config::write_json(&self.profile_path(), &profiles)
    }

    pub fn delete_profile(&self, name: &str) -> Result<DeletedProfile> {
        let _lock = self.lock()?;
        let mut profiles = self.profiles()?;
        let name = profiles.name(Some(name))?;
        let removed = profiles.profiles.remove(&name)
            .with_context(|| format!("profile {name:?} was not found"))?;
        let active_changed = profiles.active.as_ref() == Some(&name);
        if active_changed {
            profiles.active = profiles.profiles.keys().next().cloned();
        }
        self.commit(&name, Some(&removed), &profiles)?;
        remove_profile_dir(&self.dir, &removed.generation);
        remove_profile_dir(&self.dir.join("core"), &removed.core);
        Ok(DeletedProfile { active: profiles.active, active_changed })
    }

    pub fn set_port(&self, name: &str, port: u16) -> Result<()> {
        let _lock = self.lock()?;
        let mut profiles = self.profiles()?;
        let name = profiles.name(Some(name))?;
        let profile = profiles.get(&name)?;
        if profile.endpoint.mixed_port == port {
            self.check_port(&profiles, &name, port)?;
            profiles.profiles.get_mut(&name).context("missing profile")?.port_override = Some(port);
            return config::write_json(&self.profile_path(), &profiles);
        }
        let raw = config::local(&self.dir.join(&profile.generation).join("source.yaml"))?;
        let source = profile.source.clone();
        self.save(profiles, Some(&name), &raw, source, Some(port))?;
        Ok(())
    }

    fn check_port(&self, profiles: &Profiles, name: &str, port: u16) -> Result<()> {
        ensure!(port > 0, "port must be between 1 and 65535");
        if let Some((other, _)) = profiles.profiles.iter()
            .find(|(other, p)| *other != name && p.endpoint.mixed_port == port) {
            bail!("port {port} is assigned to profile {other:?}");
        }
        if let Some(current) = profiles.profiles.get(name)
            && current.endpoint.mixed_port == port && self.running_process(current)?.is_some() {
            return Ok(());
        }
        check_available(port)
    }

    fn save_name(profiles: &Profiles, name: Option<&str>, source: &Source) -> Result<String> {
        if let Some(name) = name {
            return profiles.name(Some(name));
        }
        if profiles.profiles.is_empty() {
            return Ok("default".into());
        }

        let same_source = |profile: &Profile| &profile.source == source;
        if let Some(active) = &profiles.active && profiles.get(active).is_ok_and(same_source) {
            return Ok(active.clone());
        }
        if let Some((existing, _)) = profiles.profiles.iter().find(|(_, profile)| same_source(profile)) {
            return Ok(existing.clone());
        }

        let base = match source {
            Source::File { path, .. } => path.file_stem()
                .and_then(|name| name.to_str()).map(str::trim)
                .filter(|name| !name.is_empty() && !name.chars().any(char::is_control))
                .unwrap_or("file"),
            Source::Subscription { .. } => "subscription",
        };
        if !profiles.profiles.contains_key(base) {
            return Ok(base.to_owned());
        }
        (2..).map(|suffix| format!("{base}-{suffix}"))
            .find(|name| !profiles.profiles.contains_key(name))
            .context("could not choose a profile name")
    }

    fn socket_directory(&self) -> Result<PathBuf> {
        use std::os::unix::fs::{MetadataExt, DirBuilderExt};
        let uid = unsafe { libc::geteuid() };
        let local = PathBuf::from(format!("/run/user/{uid}"));
        let directory = if crate::api::private_socket_directory(&local).is_ok() {
            local.join("clashpt")
        } else {
            if let Some(base) = ["/tmp", "/dev/shm"].into_iter().find(|base| {
                fs::symlink_metadata(base).is_ok_and(|m| m.is_dir() && m.uid() == 0 && m.mode() & 0o1000 != 0)
            }) {
                Path::new(base).join(format!("clashpt-control-{uid}"))
            } else {
                let home = std::env::var_os("HOME").context("set HOME for private control sockets")?;
                PathBuf::from(home).canonicalize()?.join(".clashpt-control")
            }
        };
        match fs::DirBuilder::new().mode(0o700).create(&directory) {
            Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e.into()),
            _ => {}
        }
        crate::api::private_socket_directory(&directory)?;
        Ok(directory)
    }

    fn control_socket(&self, directory: &Path, machine: &[u8], core: &str) -> PathBuf {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut hash = DefaultHasher::new();
        self.dir.hash(&mut hash);
        core.hash(&mut hash);
        machine.hash(&mut hash);
        directory.join(format!("{:016x}.sock", hash.finish()))
    }

    fn save(&self, mut profiles: Profiles, name: Option<&str>, raw: &[u8], source: Source, port: Option<u16>) -> Result<(String, u16)> {
        let name = Self::save_name(&profiles, name, &source)?;
        let existing = profiles.profiles.get(&name);
        let base = match &source {
            Source::File { base, .. } => Some(base.as_path()),
            Source::Subscription { .. } => None,
        };
        let mut new_core = None;
        let core = if let Some(existing) = existing {
            existing.core.clone()
        } else {
            let directory = tempfile::Builder::new().prefix("profile-").tempdir_in(self.dir.join("core"))?;
            let core = directory_name(directory.path())?;
            new_core = Some(directory);
            core
        };
        let mut port_override = port.or_else(|| existing.and_then(|p| p.port_override));
        let choose_port = |configured| {
            if let Some(port) = port_override {
                self.check_port(&profiles, &name, port)?;
                return Ok(port);
            }
            if let Err(error) = self.check_port(&profiles, &name, configured) {
                if existing.is_some() { return Err(error); }
                let available = (configured.saturating_add(1)..=u16::MAX).chain(1024..configured)
                    .find(|&port| self.check_port(&profiles, &name, port).is_ok())
                    .context("no free mixed port")?;
                port_override = Some(available);
                return Ok(available);
            }
            Ok(configured)
        };
        let socket = self.control_socket(&self.socket_directory()?, &fs::read("/etc/machine-id")?, &core);
        let (endpoint, runtime) = config::runtime(raw, existing.map(|p| &p.endpoint), false,
            base, &socket, choose_port)?;
        let staging = tempfile::Builder::new().prefix("profile-").tempdir_in(&self.dir)?;
        let generation = directory_name(staging.path())?;
        let mixed_port = endpoint.mixed_port;
        let candidate = Profile { endpoint, generation, source, core, port_override };
        config::write(&staging.path().join("source.yaml"), raw)?;
        config::write(&self.config_path(&candidate), &runtime)?;

        let validation_log = self.dir.join("validate.log");
        let log = append_log(&validation_log)?;
        let validated = self.command(&candidate)?.arg("-t")
            .stdin(Stdio::null()).stdout(log.try_clone()?).stderr(log).status()
            .context("run Mihomo configuration validation")?;
        ensure!(validated.success(), "Mihomo rejected the configuration. See {}", validation_log.display());

        let replaced = profiles.profiles.insert(name.clone(), candidate);
        if profiles.active.is_none() {
            profiles.active = Some(name.clone());
        }
        self.commit(&name, replaced.as_ref(), &profiles)?;
        let _ = staging.keep();
        if let Some(core) = new_core {
            let _ = core.keep();
        }
        if let Some(replaced) = replaced {
            remove_profile_dir(&self.dir, &replaced.generation);
        }
        Ok((name, mixed_port))
    }

    fn commit(&self, name: &str, previous: Option<&Profile>, profiles: &Profiles) -> Result<()> {
        let Some(previous) = previous else {
            return config::write_json(&self.profile_path(), profiles);
        };
        if self.running_process(previous)?.is_none() {
            return config::write_json(&self.profile_path(), profiles);
        }
        self.stop_locked(previous)?;
        let next = profiles.profiles.get(name);
        let result = (|| {
            if let Some(next) = next { self.start_locked(next)?; }
            config::write_json(&self.profile_path(), profiles)
        })();
        if let Err(error) = result {
            if let Some(next) = next { self.stop_locked(next)?; }
            if let Err(rollback) = self.start_locked(previous) {
                bail!("apply failed: {error:#}; restarting previous profile failed: {rollback:#}");
            }
            return Err(error);
        }
        Ok(())
    }

    fn running_process(&self, profile: &Profile) -> Result<Option<File>> {
        let Some(process): Option<Process> = optional_json(&self.process_path(profile))? else {
            return Ok(None);
        };
        process.open()
    }

    pub fn status(&self, name: &str) -> Result<(Endpoint, bool)> {
        let profiles = self.profiles()?;
        let profile = profiles.get(name.trim())?;
        let running = self.running_process(profile)?.is_some();
        Ok((profile.endpoint.clone(), running))
    }

    pub fn toggle(&self, name: &str) -> Result<bool> {
        let _lock = self.lock()?;
        let profiles = self.profiles()?;
        let profile = profiles.get(name)?;
        let start = self.running_process(profile)?.is_none();
        if start {
            self.start_locked(profile)?;
        } else {
            self.stop_locked(profile)?;
        }
        Ok(start)
    }

    pub fn set_running(&self, name: Option<&str>, all: bool, running: bool) -> Result<()> {
        let _lock = self.lock()?;
        let profiles = self.profiles()?;
        if !all {
            let name = profiles.name(name)?;
            return self.change_state(profiles.get(&name)?, running);
        }
        ensure!(!running || !profiles.profiles.is_empty(), "no saved profiles");
        let mut failures = Vec::new();
        for (name, profile) in &profiles.profiles {
            if let Err(error) = self.change_state(profile, running) {
                failures.push(format!("{name}: {error:#}"));
            }
        }
        ensure!(failures.is_empty(), "{}", failures.join("\n"));
        Ok(())
    }

    fn change_state(&self, profile: &Profile, running: bool) -> Result<()> {
        if !running { return self.stop_locked(profile); }
        if self.running_process(profile)?.is_some() {
            if Client::new(profile.endpoint.clone())?.ready() { return Ok(()); }
            self.stop_locked(profile)?;
        }
        self.start_locked(profile)
    }

    fn refresh_runtime(&self, profile: &Profile) -> Result<()> {
        // The copied runtime YAML can still contain the previous host's controller.
        let path = self.config_path(profile);
        let mut yaml: serde_yaml::Mapping = serde_yaml::from_slice(&config::local(&path)?)?;
        let socket = serde_yaml::Value::String(profile.endpoint.socket.to_str().context("invalid socket path")?.into());
        let mut changed = false;
        for key in ["external-controller", "secret", "authentication", "skip-auth-prefixes"] {
            changed |= yaml.remove(key).is_some();
        }
        if yaml.get("external-controller-unix") != Some(&socket) {
            yaml.insert("external-controller-unix".into(), socket);
            changed = true;
        }
        if changed { config::write(&path, serde_yaml::to_string(&yaml)?.as_bytes())?; }
        Ok(())
    }

    fn start_locked(&self, profile: &Profile) -> Result<()> {
        self.refresh_runtime(profile)?;
        let port = profile.endpoint.mixed_port;
        check_available(port)?;
        let log_path = self.core_dir(profile).join("mihomo.log");
        let log = append_log(&log_path)?;
        let mut command = self.command(profile)?;
        // Detach from the invoking terminal, including when launched over SSH.
        unsafe {
            command.pre_exec(|| {
                if libc::setsid() == -1 { Err(io::Error::last_os_error()) } else { Ok(()) }
            });
        }
        let mut child = command.stdin(Stdio::null()).stdout(log.try_clone()?).stderr(log)
            .spawn().context("start Mihomo")?;

        let result = (|| {
            let pid = child.id();
            let start_time = process_start(pid)?.context("Mihomo exited during startup")?;
            config::write_json(&self.process_path(profile), &Process { pid, start_time, boot_id: boot_id()? })?;

            let client = Client::new(profile.endpoint.clone())?;
            let deadline = Instant::now() + Duration::from_secs(10);
            while Instant::now() < deadline {
                if let Some(status) = child.try_wait()? {
                    bail!("Mihomo exited with {status}");
                }
                if client.ready() && TcpStream::connect_timeout(
                    &(Ipv4Addr::LOCALHOST, port).into(), Duration::from_millis(100),
                ).is_ok() {
                    return Ok(());
                }
                thread::sleep(Duration::from_millis(100));
            }
            bail!("timed out waiting for the Mihomo API and port {port}");
        })();

        if result.is_err() {
            let _ = child.kill();
            let _ = child.wait();
            let _ = fs::remove_file(self.process_path(profile));
            let _ = fs::remove_file(&profile.endpoint.socket);
        }
        result.with_context(|| format!("Mihomo startup failed. See {}", log_path.display()))
    }

    fn stop_locked(&self, profile: &Profile) -> Result<()> {
        if let Some(process) = self.running_process(profile)? {
            signal(&process, libc::SIGTERM)?;
            if !wait(&process, 3000)? {
                signal(&process, libc::SIGKILL)?;
                ensure!(wait(&process, 3000)?, "Mihomo did not exit");
            }
        }
        for path in [self.process_path(profile), profile.endpoint.socket.clone()] {
            if let Err(error) = fs::remove_file(path) && error.kind() != io::ErrorKind::NotFound {
                return Err(error.into());
            }
        }
        Ok(())
    }
}

fn check_available(port: u16) -> Result<()> {
    let _tcp = TcpListener::bind(("127.0.0.1", port)).with_context(|| format!("TCP port {port} is unavailable"))?;
    UdpSocket::bind(("127.0.0.1", port)).with_context(|| format!("UDP port {port} is unavailable"))?;
    Ok(())
}

fn valid_directory(name: &str) -> bool {
    name.starts_with("profile-") && !name.contains('/')
}

fn remove_profile_dir(parent: &Path, name: &str) {
    if valid_directory(name) {
        let _ = fs::remove_dir_all(parent.join(name));
    }
}

fn directory_name(path: &Path) -> Result<String> {
    Ok(path.file_name().and_then(|name| name.to_str()).context("profile directory name")?.to_owned())
}

fn optional_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<Option<T>> {
    match File::open(path) {
        Ok(file) => Ok(Some(serde_json::from_reader(file).with_context(|| format!("decode {}", path.display()))?)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

fn append_log(path: &Path) -> Result<File> {
    let mut file = OpenOptions::new().create(true).append(true).mode(0o600).open(path)?;
    writeln!(file)?;
    Ok(file)
}

fn process_start(pid: u32) -> Result<Option<String>> {
    let stat = match fs::read_to_string(format!("/proc/{pid}/stat")) {
        Ok(stat) => stat,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let (_, fields) = stat.rsplit_once(')').context("invalid process stat")?;
    let mut fields = fields.split_whitespace();
    if matches!(fields.next(), Some("Z" | "X")) {
        return Ok(None);
    }
    Ok(Some(fields.nth(18).context("process start time missing")?.to_owned()))
}

fn boot_id() -> Result<String> {
    Ok(fs::read_to_string("/proc/sys/kernel/random/boot_id")?)
}

impl Process {
    fn open(&self) -> Result<Option<File>> {
        if boot_id()? != self.boot_id {
            return Ok(None);
        }
        if process_start(self.pid)?.as_ref() != Some(&self.start_time) {
            return Ok(None);
        }
        let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, self.pid, 0) };
        if fd < 0 {
            let error = io::Error::last_os_error();
            if error.raw_os_error() == Some(libc::ESRCH) {
                return Ok(None);
            }
            return Err(error).context("open Mihomo process handle (requires Linux 5.3 or later)");
        }
        let file = unsafe { File::from_raw_fd(fd as _) };
        Ok((process_start(self.pid)?.as_ref() == Some(&self.start_time)).then_some(file))
    }
}

fn signal(process: &File, sig: i32) -> Result<()> {
    let result = unsafe {
        libc::syscall(libc::SYS_pidfd_send_signal, process.as_raw_fd(), sig, std::ptr::null::<libc::siginfo_t>(), 0)
    };
    if result < 0 {
        let error = io::Error::last_os_error();
        if error.raw_os_error() != Some(libc::ESRCH) {
            return Err(error).context("signal Mihomo");
        }
    }
    Ok(())
}

fn wait(process: &File, timeout_ms: i32) -> Result<bool> {
    let mut fd = libc::pollfd { fd: process.as_raw_fd(), events: libc::POLLIN, revents: 0 };
    let result = unsafe { libc::poll(&mut fd, 1, timeout_ms) };
    if result < 0 {
        return Err(io::Error::last_os_error()).context("wait for Mihomo");
    }
    Ok(result > 0)
}
