mod tui;

use std::collections::HashSet;
use std::path::PathBuf;
use std::process::{Command, ExitCode, ExitStatus};

use anyhow::{Context, Result};
use clap::builder::{PossibleValuesParser, TypedValueParser};
use clap::{Args, Parser, Subcommand};
use tackroom::{
    Acp, Api, Detected, Endpoint, HARNESSES, Harness, Package, Scope, Source, Usage, WindowKind,
};

const STALE_AFTER_SECS: i64 = 3600;

#[derive(Parser)]
#[command(
    name = "tackroom",
    version,
    about = "Exercise the tackroom library from a terminal"
)]
struct Cli {
    #[command(subcommand)]
    command: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    #[command(about = "List harness installs found on this machine")]
    Detect,

    #[command(about = "List supported harnesses with their portable and endpoint support")]
    Harnesses {
        #[arg(value_parser = harness_arg())]
        harness: Option<&'static Harness>,
    },

    #[command(about = "Install a harness globally or into a portable prefix")]
    Install {
        #[arg(value_parser = harness_arg())]
        harness: &'static Harness,

        #[arg(long, help = "Version to install instead of the latest")]
        version: Option<String>,

        #[arg(long, help = "Install into this prefix with its own state directory")]
        portable: Option<PathBuf>,
    },

    #[command(about = "Remove a harness install")]
    Uninstall {
        #[command(flatten)]
        target: Target,

        #[arg(long, help = "Also delete the state directory, including login data")]
        purge_state: bool,
    },

    #[command(about = "Reinstall a harness at its latest version")]
    Update {
        #[command(flatten)]
        target: Target,
    },

    #[command(about = "Show usage limits and cost")]
    Usage {
        #[arg(value_parser = harness_arg())]
        harness: Option<&'static Harness>,

        #[arg(long, requires = "harness", help = "Prefix of a portable install")]
        portable: Option<PathBuf>,
    },

    #[command(about = "Show the environment tackroom sets for a harness")]
    Env {
        #[command(flatten)]
        target: Target,

        #[command(flatten)]
        endpoint: EndpointArgs,
    },

    #[command(about = "Run a harness as an ACP agent over stdio")]
    Acp {
        #[command(flatten)]
        target: Target,

        #[command(flatten)]
        endpoint: EndpointArgs,
    },

    #[command(about = "Run a harness with the arguments after --")]
    Run {
        #[command(flatten)]
        target: Target,

        #[command(flatten)]
        endpoint: EndpointArgs,

        #[arg(last = true)]
        args: Vec<String>,
    },

    #[command(about = "Browse detected installs")]
    Tui,
}

#[derive(Args)]
struct Target {
    #[arg(value_parser = harness_arg())]
    harness: &'static Harness,

    #[arg(long, help = "Prefix of a portable install")]
    portable: Option<PathBuf>,
}

impl Target {
    fn detect(&self) -> Result<Detected> {
        let harness = self.harness;

        match &self.portable {
            Some(prefix) => Ok(tackroom::open(harness, &std::path::absolute(prefix)?)?),
            None => tackroom::scan([harness])
                .into_iter()
                .next()
                .with_context(|| format!("no {} install found", harness.id)),
        }
    }
}

#[derive(Args)]
struct EndpointArgs {
    #[arg(long, value_parser = api_arg(), requires_all = ["base_url", "api_key", "model"])]
    api: Option<Api>,

    #[arg(long, requires = "api")]
    base_url: Option<String>,

    #[arg(long, requires = "api")]
    api_key: Option<String>,

    #[arg(long, requires = "api")]
    model: Option<String>,
}

impl EndpointArgs {
    fn apply(self, detected: &mut Detected) -> Result<Option<String>> {
        let (Some(api), Some(base_url), Some(api_key), Some(model)) =
            (self.api, self.base_url, self.api_key, self.model)
        else {
            return Ok(None);
        };

        let endpoint = Endpoint {
            base_url,
            api_key,
            model,
        };

        detected.install.set_endpoint(api, &endpoint)?;

        Ok(Some(endpoint.api_key))
    }
}

fn harness_arg() -> impl TypedValueParser<Value = &'static Harness> {
    PossibleValuesParser::new(HARNESSES.iter().map(|h| h.id))
        .try_map(|id| tackroom::harness(&id).ok_or("unknown harness"))
}

fn api_arg() -> impl TypedValueParser<Value = Api> {
    PossibleValuesParser::new(Api::ALL.map(Api::name)).try_map(|name| {
        Api::ALL
            .into_iter()
            .find(|api| api.name() == name)
            .ok_or("unknown api")
    })
}

fn main() -> Result<ExitCode> {
    match Cli::parse().command {
        Cmd::Detect => print_table(&tackroom::scan(HARNESSES)),
        Cmd::Harnesses { harness } => print_harnesses(harness),
        Cmd::Install {
            harness,
            version,
            portable,
        } => run_install(harness, version.as_deref(), portable)?,
        Cmd::Uninstall {
            target,
            purge_state,
        } => {
            let found = target.detect()?;
            tackroom::uninstall(&found.install, purge_state)?;
            println!(
                "Removed {} from {}",
                target.harness.id,
                found.install.bin.display()
            );
        }
        Cmd::Update { target } => {
            let before = target.detect()?.install;
            let after = tackroom::install(target.harness, before.scope.clone(), None)?;
            println!(
                "Updated {} {} -> {}",
                target.harness.id,
                version_or_unknown(&before.version),
                version_or_unknown(&after.version)
            );
        }
        Cmd::Usage { harness, portable } => run_usage(harness, portable)?,
        Cmd::Env { target, endpoint } => {
            let mut found = target.detect()?;
            let secret = endpoint.apply(&mut found)?;
            print_env(&found.install, secret.as_deref());
        }
        Cmd::Acp { target, endpoint } => {
            let mut found = target.detect()?;
            endpoint.apply(&mut found)?;
            let command = found
                .acp_command()
                .with_context(|| format!("{} has no ACP command", target.harness.id))?;

            return run(command, target.harness);
        }
        Cmd::Run {
            target,
            endpoint,
            args,
        } => {
            let mut found = target.detect()?;
            endpoint.apply(&mut found)?;
            let mut command = found.install.command();
            command.args(args);

            return run(command, target.harness);
        }
        Cmd::Tui => tui::run(|| tackroom::scan(HARNESSES))?,
    }

    Ok(ExitCode::SUCCESS)
}

fn run(mut command: Command, harness: &Harness) -> Result<ExitCode> {
    let status = command
        .status()
        .with_context(|| format!("failed to start {}", harness.id))?;

    Ok(exit_code(status))
}

fn print_table(detected: &[Detected]) {
    if detected.is_empty() {
        println!("No harness installs found.");
        return;
    }

    println!(
        "{:<12} {:<10} {:<10} {:<8} {:<8} PATH",
        "HARNESS", "VERSION", "SOURCE", "LOGIN", "ACP"
    );

    for d in detected {
        println!(
            "{:<12} {:<10} {:<10} {:<8} {:<8} {}",
            d.install.harness.id,
            version_or_unknown(&d.install.version),
            source_label(&d.source),
            login_label(d.logged_in),
            acp_label(d),
            d.install.bin.display(),
        );
    }
}

fn print_harnesses(only: Option<&Harness>) {
    print!("{:<12} {:<9} {:<9}", "HARNESS", "PACKAGE", "PORTABLE");

    for api in Api::ALL {
        print!(" {:<17}", api.name().to_uppercase());
    }

    println!();

    for harness in HARNESSES
        .iter()
        .filter(|h| only.is_none_or(|only| h.id == only.id))
    {
        let package = match harness.package {
            Package::Npm(_) => "npm",
            Package::Uv(_) => "uv",
            Package::Registry(_) => "registry",
            Package::Manifest { .. } => "manifest",
        };

        print!(
            "{:<12} {:<9} {:<9}",
            harness.id,
            package,
            yes_no(harness.portable())
        );

        for api in Api::ALL {
            print!(" {:<17}", yes_no(harness.supports(api)));
        }

        println!();
    }
}

fn run_install(
    harness: &'static Harness,
    version: Option<&str>,
    portable: Option<PathBuf>,
) -> Result<()> {
    let scope = match portable {
        Some(prefix) => Scope::Portable(std::path::absolute(prefix)?),
        None => Scope::Global,
    };

    if matches!(scope, Scope::Portable(_)) && !harness.portable() {
        eprintln!(
            "warning: {} cannot move its state directory; this install shares global state",
            harness.id
        );
    }

    let install = tackroom::install(harness, scope, version)?;

    println!(
        "Installed {} {} at {}",
        harness.id,
        version_or_unknown(&install.version),
        install.bin.display()
    );

    Ok(())
}

fn run_usage(only: Option<&'static Harness>, portable: Option<PathBuf>) -> Result<()> {
    let detected = match (only, portable) {
        (Some(harness), portable) => vec![Target { harness, portable }.detect()?],
        (None, _) => tackroom::scan(HARNESSES),
    };

    let mut seen = HashSet::new();

    for d in detected {
        let id = d.install.harness.id;

        if !seen.insert((id, d.state_dir.clone())) {
            continue;
        }

        if let Some(account) = d.account() {
            let email = account.email.as_deref().unwrap_or("-");
            let plan = account.plan.as_deref().unwrap_or("-");
            println!("{id:<12} {:<16} {email}  {plan}", "account");
        }

        match d.usage() {
            Some(usage) => print_usage(id, &usage),
            None if only.is_some() => println!("{id:<12} usage unavailable"),
            None => {}
        }
    }

    Ok(())
}

fn exit_code(status: ExitStatus) -> ExitCode {
    let code = status
        .code()
        .and_then(|c| u8::try_from(c).ok())
        .unwrap_or(1);

    ExitCode::from(code)
}

fn print_usage(id: &str, usage: &Usage) {
    if jiff::Timestamp::now().as_second() - usage.fetched_at > STALE_AFTER_SECS {
        println!("{id:<12} {:<16} {}", "as of", local_time(usage.fetched_at));
    }

    for w in &usage.windows {
        let resets = w
            .resets_at
            .map(|at| format!("  resets {}", local_time(at)))
            .unwrap_or_default();

        println!(
            "{id:<12} {:<16} {:>5.1}%{resets}",
            window_label(&w.kind),
            w.used_percent
        );
    }

    if let Some(cost) = &usage.cost {
        println!(
            "{id:<12} {:<16} ${:.2}  {} tokens since {}",
            "cost",
            cost.usd,
            cost.tokens,
            local_time(cost.since)
        );
    }
}

fn window_label(kind: &WindowKind) -> String {
    match kind {
        WindowKind::Session => "session".to_owned(),
        WindowKind::Weekly => "weekly".to_owned(),
        WindowKind::WeeklyModel(model) => format!("weekly {model}"),
        WindowKind::Minutes(m) if m % 1440 == 0 => format!("{}d", m / 1440),
        WindowKind::Minutes(m) if m % 60 == 0 => format!("{}h", m / 60),
        WindowKind::Minutes(m) => format!("{m}m"),
    }
}

fn local_time(unix: i64) -> String {
    jiff::Timestamp::from_second(unix)
        .map(|t| {
            t.to_zoned_datetime(jiff::tz::TimeZone::system())
                .strftime("%Y-%m-%d %H:%M")
                .to_string()
        })
        .unwrap_or_else(|_| unix.to_string())
}

fn print_env(install: &tackroom::Install, secret: Option<&str>) {
    let mask = |value: &str| match secret {
        Some(secret) if !secret.is_empty() => value.replace(secret, "***"),
        _ => value.to_owned(),
    };

    for (key, value) in &install.env {
        println!("{key}={}", mask(value));
    }

    if !install.args.is_empty() {
        println!("args: {}", mask(&install.args.join(" ")));
    }
}

fn version_or_unknown(version: &Option<String>) -> &str {
    version.as_deref().unwrap_or("unknown")
}

fn source_label(source: &Source) -> &'static str {
    match source {
        Source::Tackroom => "tackroom",
        Source::Path => "PATH",
        Source::Known(label) => label,
    }
}

fn login_label(logged_in: Option<bool>) -> &'static str {
    match logged_in {
        Some(true) => "yes",
        Some(false) => "no",
        None => "unknown",
    }
}

fn acp_label(d: &Detected) -> &'static str {
    match d.install.harness.acp {
        Acp::Native { .. } => "native",
        Acp::Adapter { .. } if d.adapter.is_some() => "adapter",
        _ => "none",
    }
}

fn yes_no(value: bool) -> &'static str {
    if value { "yes" } else { "no" }
}
