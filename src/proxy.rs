use crate::status;
use anyhow::Result;
use clap::Args;
use std::{ffi::OsString, io::{self, Write}, os::unix::process::CommandExt, process::Command};

const VARIABLES: &str = "HTTP_PROXY HTTPS_PROXY ALL_PROXY http_proxy https_proxy all_proxy";

#[derive(Args)]
pub(crate) struct Output {
    /// Emit plain export or unset commands for shell integration
    #[arg(long)]
    shell: bool,
    #[arg(long, hide = true, conflicts_with = "shell")]
    applied: bool,
}

fn variables(port: u16) -> impl Iterator<Item = (&'static str, String)> {
    VARIABLES.split_whitespace().map(move |name| {
        let scheme = if name.eq_ignore_ascii_case("all_proxy") { "socks5h" } else { "http" };
        (name, format!("{scheme}://127.0.0.1:{port}"))
    })
}

pub(crate) fn run(port: u16, command: &[OsString]) -> Result<()> {
    let error = Command::new(&command[0]).args(&command[1..]).envs(variables(port))
        .env_remove("CLASHPT_PROXY_PROFILE").exec();
    Err(error.into())
}

pub(crate) fn print(endpoint: Option<crate::api::Endpoint>, name: Option<&str>, options: &Output) -> Result<()> {
    let stdout = io::stdout();
    let mut output = stdout.lock();
    let enabled = endpoint.is_some();
    let lines = if let Some(endpoint) = endpoint {
        let port = endpoint.mixed_port;
        if options.applied {
            vec![
                "Proxy environment enabled".into(),
                format!("HTTP proxy  : 127.0.0.1:{port}"),
                format!("SOCKS5 proxy: 127.0.0.1:{port}"),
            ]
        } else {
            variables(port).map(|(name, address)| format!("export {name}='{address}'")).collect()
        }
    } else if options.applied {
        vec!["Proxy environment cleared".into()]
    } else {
        vec![format!("unset {VARIABLES}")]
    };

    if options.shell {
        if let Some(profile) = name {
            let quoted = profile.replace("'", "'\\''");
            writeln!(output, "export CLASHPT_PROXY_PROFILE='{quoted}'")?;
        } else {
            writeln!(output, "unset CLASHPT_PROXY_PROFILE")?;
        }
        for line in lines {
            writeln!(output, "{line}")?;
        }
        Ok(())
    } else {
        let rows = lines.into_iter().enumerate().map(|(index, line)| {
            if options.applied && index == 0 {
                status::operation_line(enabled, &line, &stdout)
            } else {
                (line.clone(), line)
            }
        }).collect();
        status::write_box(&mut output, rows)
    }
}
