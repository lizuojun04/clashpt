mod api;
mod config;
mod gateway;
mod proxy;
mod service;
mod settings;
mod status;
mod system;
mod tui;

use anyhow::{Context, Result, bail, ensure};
use api::Client;
use clap::{Args, CommandFactory, Parser, Subcommand};
use service::Service;
use std::{io::{self, Write}, path::PathBuf};

#[derive(Parser)]
#[command(version, arg_required_else_help = true, about = "Manage Mihomo from the terminal")]
struct Cli {
    #[arg(long, global = true, env = "CLASHPT_DATA_DIR")]
    data_dir: Option<PathBuf>,
    #[arg(long, global = true, env = "CLASHPT_MIHOMO", default_value = "mihomo")]
    mihomo: PathBuf,
    #[arg(long, global = true, help = "Use the system service with TUN")]
    system: bool,
    #[command(subcommand)]
    command: Option<Command>,
    /// Print the shell completion script
    #[arg(long, value_name = "SHELL", value_parser = ["zsh"])]
    completion: Option<String>,
}

#[derive(Subcommand)]
enum Command {
    /// Open the interactive Mihomo dashboard
    Tui {
        /// Initially inspect this profile
        name: Option<String>,
        /// Read ClashPT settings from this YAML file (default: ~/.config/clashpt/clashpt.yaml)
        #[arg(long)]
        config: Option<PathBuf>,
    },
    /// Start a profile or all profiles
    Start(Target),
    /// Stop a profile or all profiles
    Stop(Target),
    /// Configure Bash/Zsh proxy variables or print shell commands
    #[command(subcommand)]
    Proxy(Proxy),
    /// Show service status and the local proxy address
    Status {
        /// Show one profile in detail (default: list all)
        name: Option<String>,
        #[arg(long)]
        json: bool,
        /// Read status indicator settings from this YAML file (default: ~/.config/clashpt/clashpt.yaml)
        #[arg(long)]
        config: Option<PathBuf>,
    },
    /// Manage a local configuration or subscription
    #[command(subcommand)]
    Profile(Profile),
    /// List and switch proxy group selections
    Nodes {
        #[arg(long, global = true)]
        profile: Option<String>,
        #[command(subcommand)]
        command: Nodes,
    },
    /// Run a command using a running profile's proxy variables
    Run {
        name: String,
        #[arg(required = true, trailing_var_arg = true, allow_hyphen_values = true)]
        command: Vec<std::ffi::OsString>,
    },
    /// Install or update the system service as an administrator
    #[command(subcommand)]
    System(System),
    #[command(hide = true)]
    InstallSettings,
    #[command(hide = true)]
    UninstallRuntime,
}

#[derive(Args)]
struct Target {
    /// Profile name (defaults to the selected profile)
    name: Option<String>,
    /// Apply to every saved profile
    #[arg(long, conflicts_with = "name")]
    all: bool,
}

#[derive(Subcommand)]
enum Proxy {
    /// Export proxy variables for the configured mixed port
    On {
        name: Option<String>,
        #[command(flatten)]
        output: proxy::Output,
    },
    /// Unset proxy variables
    Off(proxy::Output),
}

#[derive(Subcommand)]
enum Profile {
    /// Save a complete Mihomo configuration file
    Import {
        path: PathBuf,
        /// Pin the local HTTP/SOCKS5 port across updates
        #[arg(long, value_parser = clap::value_parser!(u16).range(1..))]
        port: Option<u16>,
        /// Profile name (default: reuse the source or pick a new name)
        #[arg(long)]
        name: Option<String>,
    },
    /// Save a URL returning a complete Mihomo configuration
    Subscribe {
        /// Omit the URL to read it from standard input
        url: Option<String>,
        /// Pin the local HTTP/SOCKS5 port across updates
        #[arg(long, value_parser = clap::value_parser!(u16).range(1..))]
        port: Option<u16>,
        /// Profile name (default: reuse the source or pick a new name)
        #[arg(long)]
        name: Option<String>,
    },
    /// List saved profiles and show their ports and running states
    List {
        #[arg(long)]
        json: bool,
    },
    /// Read or change a profile's local HTTP/SOCKS5 port
    Port {
        name: String,
        #[arg(value_parser = clap::value_parser!(u16).range(1..))]
        port: Option<u16>,
    },
    /// Select a profile for commands that omit a name
    Use { name: String },
    /// Delete a saved profile
    #[command(visible_alias = "remove")]
    Delete { name: String },
    /// Download a saved subscription again (default: the selected profile)
    Update { name: Option<String> },
    /// Write a profile's original YAML to standard output (default: the selected profile)
    Export { name: Option<String> },
}

#[derive(Subcommand)]
enum Nodes {
    /// List groups, their current selection, and available nodes
    List {
        #[arg(long)]
        json: bool,
    },
    /// Select a node or nested group
    Select { group: String, node: String },
}

#[derive(Subcommand)]
enum System {
    /// Remove files owned by the system deployment
    Remove { #[arg(long)] keep_mihomo: bool },
    /// Install/update the service, start TUN and grant API access to a user
    Apply {
        config: PathBuf,
        /// Numeric UID allowed to control the service (default: SUDO_UID)
        #[arg(long)]
        uid: Option<u32>,
        /// Read system.gateway_workers from this ClashPT settings file
        #[arg(long)]
        settings: Option<PathBuf>,
    },
    #[command(hide = true)]
    ServeApi { credentials: PathBuf, socket: PathBuf },
}

fn run(cli: Cli) -> Result<()> {
    if cli.completion.is_some() {
        ensure!(cli.command.is_none(), "--completion must be used without a subcommand");
        // Sourcing the generated script registers its function through compdef.
        println!("(( $+functions[compdef] )) || {{ autoload -Uz compinit && compinit -i; }}");
        clap_complete::generate(clap_complete::shells::Zsh, &mut Cli::command(), "clashpt", &mut io::stdout());
        return Ok(());
    }
    let command = cli.command.context("specify a command or --completion zsh")?;
    if matches!(command, Command::InstallSettings) {
        return settings::Settings::install_defaults();
    }

    if let Command::System(System::Remove { keep_mihomo }) = command { return system::remove(keep_mihomo); }

    if let Command::System(System::Apply { config, uid, settings }) = command {
        let uid = uid.or_else(|| std::env::var("SUDO_UID").ok()?.parse().ok())
            .context("pass --uid with the UID of the user who will control the service")?;
        let workers = match settings {
            Some(path) => settings::Settings::load(Some(&path))?.system.gateway_workers,
            None => None,
        };
        return system::apply(&config, &cli.mihomo, uid, workers);
    }

    if let Command::System(System::ServeApi { credentials, socket }) = command {
        return gateway::run(&credentials, &socket);
    }

    if let Command::Proxy(Proxy::Off(ref output)) = command {
        return proxy::print(None, None, output);
    }

    let service = if cli.system { None } else { Some(Service::new(cli.data_dir, cli.mihomo)?) };
    let endpoint = |name: Option<&str>| -> Result<(Option<String>, api::Endpoint)> {
        if let Some(service) = &service {
            let (name, endpoint) = service.endpoint(name)?;
            Ok((Some(name), endpoint))
        } else {
            ensure!(name.is_none(), "system mode has a single instance");
            Ok((None, system::endpoint()?))
        }
    };
    let change_state = |target: Target, running: bool| -> Result<()> {
        if let Some(service) = &service {
            service.set_running(target.name.as_deref(), target.all, running)?;
            if target.all {
                return status::print_profiles(&service.list_profiles()?, None);
            }
        } else {
            ensure!(!target.all && target.name.is_none(), "system mode has a single instance");
            system::control(if running { "start" } else { "stop" })?;
        }
        status::print_state(running)
    };

    match command {
        Command::Tui { config, name } => {
            let (backend, workers) = if let Some(service) = &service {
                (tui::Backend::user(service.clone(), name)?, None)
            } else {
                ensure!(name.is_none(), "system mode has a single instance");
                let settings = system::client_settings()?;
                (tui::Backend::system(Client::new(settings.endpoint)?), Some(settings.workers))
            };
            tui::run(backend, config.as_deref(), workers)?;
        }
        Command::Start(target) => change_state(target, true)?,
        Command::Stop(target) => change_state(target, false)?,
        Command::Proxy(Proxy::On { name, output }) => {
            let (name, endpoint) = endpoint(name.as_deref())?;
            proxy::print(Some(endpoint), name.as_deref(), &output)?;
        }
        Command::Proxy(Proxy::Off(_)) => unreachable!(),
        Command::Run { name, command } => {
            let service = service.context("run requires a user profile")?;
            let (endpoint, running) = service.status(&name)?;
            ensure!(running, "profile {name:?} is stopped");
            proxy::run(endpoint.mixed_port, &command)?;
        }
        Command::Status { json, config, name } => match &service {
            Some(service) => {
                if let Some(name) = name {
                    let (endpoint, running) = service.status(&name)?;
                    status::print(Some(endpoint), running, json, config.as_deref())?;
                } else {
                    let profiles = service.list_profiles()?;
                    if json {
                        println!("{}", serde_json::to_string(&profiles)?);
                    } else {
                        status::print_profiles(&profiles, config.as_deref())?;
                    }
                }
            }
            None => {
                ensure!(name.is_none(), "system mode has a single instance");
                let endpoint = system::endpoint()?;
                let running = Client::new(endpoint.clone())?.ready();
                status::print(Some(endpoint), running, json, config.as_deref())?;
            }
        },
        Command::Profile(profile) => {
            let Some(service) = service else {
                bail!("use profile commands in user mode, then run sudo clashpt system apply <file>");
            };
            match profile {
                Profile::Import { path, name, port } => {
                    let (name, port) = service.import(&path, name.as_deref(), port)?;
                    status::print_success(&format!("Saved profile {name} · 127.0.0.1:{port}"))?;
                }
                Profile::Subscribe { url, name, port } => {
                    let url = match url {
                        Some(url) => url,
                        None => {
                            let mut url = String::new();
                            io::stdin().read_line(&mut url)?;
                            url.trim().to_owned()
                        }
                    };
                    ensure!(!url.is_empty(), "provide a subscription URL");
                    let (name, port) = service.subscribe(url, name.as_deref(), port)?;
                    status::print_success(&format!("Saved profile {name} · 127.0.0.1:{port}"))?;
                }
                Profile::List { json } => {
                    let profiles = service.list_profiles()?;
                    if json {
                        println!("{}", serde_json::to_string(&profiles)?);
                    } else {
                        status::print_profiles(&profiles, None)?;
                    }
                }
                Profile::Port { name, port } => {
                    if let Some(port) = port {
                        service.set_port(&name, port)?;
                        status::print_success(&format!("{name} · 127.0.0.1:{port}"))?;
                    } else {
                        println!("{}", service.endpoint(Some(&name))?.1.mixed_port);
                    }
                }
                Profile::Use { name } => {
                    service.activate(&name)?;
                    status::print_success(&format!("Selected profile: {}", name.trim()))?;
                }
                Profile::Delete { name } => {
                    let deleted = service.delete_profile(&name)?;
                    status::print_success(&deleted.message(&name))?;
                }
                Profile::Update { name } => {
                    let (name, port) = service.update(name.as_deref())?;
                    status::print_success(&format!("Updated profile {name} · 127.0.0.1:{port}"))?;
                }
                Profile::Export { name } => io::stdout().lock().write_all(&service.export(name.as_deref())?)?,
            }
        }
        Command::Nodes { command, profile } => {
            let client = Client::new(endpoint(profile.as_deref())?.1)?;
            match command {
                Nodes::List { json: true } => {
                    println!("{}", serde_json::to_string(&client.groups()?)?);
                }
                Nodes::List { json: false } => status::print_nodes(&client.groups()?)?,
                Nodes::Select { group, node } => {
                    client.select(&group, &node)?;
                    status::print_success("Node switched")?;
                }
            }
        }
        Command::UninstallRuntime => service.context("expected user mode")?.uninstall_runtime()?,
        Command::System(_) | Command::InstallSettings => unreachable!(),
    }
    Ok(())
}

fn main() {
    let cli = Cli::parse();
    let profile_operation = matches!(&cli.command,
        Some(Command::Profile(Profile::Import { .. } | Profile::Subscribe { .. } | Profile::Delete { .. })));
    if let Err(error) = run(cli) {
        let message = format!("clashpt: {error:#}");
        if !profile_operation || status::print_failure(&message).is_err() {
            eprintln!("{message}");
        }
        std::process::exit(1);
    }
}
