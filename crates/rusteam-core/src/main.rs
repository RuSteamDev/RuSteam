use std::path::PathBuf;

use anyhow::{bail, Context as _, Result};
use rusteam_core::steam::flag::{self, DisableOutcome, EnableOutcome};
use rusteam_core::steam::{self, SteamInstall};
use rusteam_core::{compat, daemon, logging, theme, Config, State};
use rusteam_injector::art::{self, AssetKind};
use rusteam_injector::style::{self, TargetReport, MAX_CSS_BYTES, TEST_CSS};
use rusteam_injector::{probe_debug_port, PortProbe};
use tracing::info;

const USAGE: &str = "\
Usage: rusteam-core [COMMAND]

Commands:
  (none)          Service: applies the active theme to Steam and keeps watching (stop with Ctrl+C)
  themes          Lists the themes folder and the available themes
  anticheat APPID Scans the game's folder for anti-cheat (EAC, BattlEye, ...) signatures
  art set APPID KIND FILE   Replaces a game's artwork (KIND: portrait, hero, logo, landscape; PNG/JPEG)
  art clear APPID KIND      Removes the custom artwork (reverts to the default)
  status          Shows the state of Steam, the flag file and the debug port
  flag enable     Creates the debug flag file (Steam must be restarted)
  flag disable    Deletes the flag file, only if RuSteam created it
  inject [FILE]   Injects CSS into the running Steam UI (without FILE, uses the test CSS: rotates colors)
  cleanup         Undo everything RuSteam changed (used by the uninstaller)
  uninject        Removes the CSS RuSteam injected from the Steam UI
  help            Shows this help";

enum Command {
    Daemon,
    Status,
    FlagEnable,
    FlagDisable,
    Inject(Option<PathBuf>),
    Uninject,
    Cleanup,
    Themes,
    AntiCheat(u32),
    ArtSet(u32, AssetKind, PathBuf),
    ArtClear(u32, AssetKind),
    Help,
}

fn parse_app_id(text: &str) -> Result<u32> {
    match text.parse::<u32>() {
        Ok(id) if id > 0 => Ok(id),
        _ => bail!("invalid game ID (appid): {text}"),
    }
}

fn parse_kind(text: &str) -> Result<AssetKind> {
    text.parse::<AssetKind>().map_err(|e| anyhow::anyhow!(e))
}

fn parse_args(args: &[String]) -> Result<Command> {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    Ok(match args.as_slice() {
        [] => Command::Daemon,
        ["status"] => Command::Status,
        ["flag", "enable"] => Command::FlagEnable,
        ["flag", "disable"] => Command::FlagDisable,
        ["inject"] => Command::Inject(None),
        ["inject", file] => Command::Inject(Some(PathBuf::from(file))),
        ["uninject"] => Command::Uninject,
        ["cleanup"] => Command::Cleanup,
        ["themes"] => Command::Themes,
        ["anticheat", app] => Command::AntiCheat(parse_app_id(app)?),
        ["art", "set", app, kind, file] => {
            Command::ArtSet(parse_app_id(app)?, parse_kind(kind)?, PathBuf::from(file))
        }
        ["art", "clear", app, kind] => Command::ArtClear(parse_app_id(app)?, parse_kind(kind)?),
        ["help" | "--help" | "-h"] => Command::Help,
        other => bail!("unknown command: {}\n\n{USAGE}", other.join(" ")),
    })
}

struct Context {
    config: Config,
    config_path: PathBuf,
    state_path: PathBuf,
}

fn detect_steam(ctx: &Context) -> Result<SteamInstall> {
    Ok(steam::detect(ctx.config.general.steam_path.as_deref())?)
}

fn compat_label(decision: compat::Decision) -> String {
    match decision {
        compat::Decision::Allow => "compatible".to_string(),
        compat::Decision::AllowWithWarning(reason) => {
            format!("WARNING: {reason}; continuing because mode is `warn`")
        }
        compat::Decision::Block(reason) => {
            format!("BLOCKED: {reason}; injection is disabled (see the `[compat]` setting)")
        }
    }
}

fn print_status(ctx: &Context) -> Result<()> {
    let steam = detect_steam(ctx)?;
    let port = ctx.config.injector.debug_port;
    println!("Steam directory: {}", steam.root().display());
    let build = steam.client_version();
    match &build {
        Ok(v) => println!("Steam version  : {v}"),
        Err(e) => println!("Steam version  : could not be read ({e})"),
    }
    println!(
        "Compatibility  : {}",
        compat_label(compat::decide(build.ok(), &ctx.config.compat))
    );
    let status = flag::status(&steam, &ctx.state_path)?;
    println!("Flag file      : {}", daemon::flag_label(status));
    println!(
        "Debug port     : {port} {}",
        daemon::port_label(probe_debug_port(port))
    );
    println!("Config         : {}", ctx.config_path.display());
    Ok(())
}

fn flag_enable(ctx: &Context) -> Result<()> {
    let steam = detect_steam(ctx)?;
    match flag::enable(&steam, &ctx.state_path)? {
        EnableOutcome::Created => {
            println!("Flag file created: {}", steam.debug_flag_path().display());
            println!("The debug port opens once Steam is restarted.");
            println!(
                "WARNING: While the port is open, any local program on this computer can \
                 control the Steam UI. Run `flag disable` when you are done."
            );
        }
        EnableOutcome::AlreadyPresent { owned } => {
            let who = if owned {
                "created by RuSteam"
            } else {
                "not created by RuSteam"
            };
            println!("Flag file already exists ({who}); no changes made.");
        }
    }
    Ok(())
}

fn flag_disable(ctx: &Context) -> Result<()> {
    let steam = detect_steam(ctx)?;
    match flag::disable(&steam, &ctx.state_path)? {
        DisableOutcome::Removed => println!("Flag file deleted. Restart Steam."),
        DisableOutcome::Absent => println!("Flag file does not exist."),
        DisableOutcome::NotOwned => println!(
            "Flag file was not created by RuSteam; left untouched. \
             Delete it manually if needed: {}",
            steam.debug_flag_path().display()
        ),
    }
    Ok(())
}

/// Verifies the port really belongs to Steam before injecting.
fn require_steam_port(ctx: &Context) -> Result<u16> {
    if !ctx.config.injector.enabled {
        bail!("injection is disabled in the config (injector.enabled = false)");
    }
    let port = ctx.config.injector.debug_port;
    match probe_debug_port(port) {
        PortProbe::Steam => Ok(port),
        PortProbe::Closed => bail!(
            "debug port ({port}) is closed. Run `flag enable` and restart Steam; \
             see `status` for details."
        ),
        PortProbe::Other => {
            bail!("Steam is not responding on port {port}; another program may be using it")
        }
    }
}

fn print_reports(reports: &[TargetReport], done: &str) -> Result<()> {
    let mut failed = 0;
    for r in reports {
        match &r.outcome {
            Ok(true) => println!("  ✓ {} ({done})", r.title),
            Ok(false) => println!("  - {} (nothing to do)", r.title),
            Err(e) => {
                failed += 1;
                println!("  ✗ {}: {e}", r.title);
            }
        }
    }
    println!("{} targets processed, {failed} failed.", reports.len());
    if reports.is_empty() {
        bail!("no page targets found");
    }
    if failed == reports.len() {
        bail!("could not apply to any target");
    }
    Ok(())
}

/// Passes through the Steam version lock; returns an error if blocked.
fn require_compat(ctx: &Context, what: &str) -> Result<()> {
    let build = detect_steam(ctx)?.client_version().ok();
    match compat::decide(build, &ctx.config.compat) {
        compat::Decision::Block(reason) => bail!(
            "{reason}; {what} was not performed. To try at your own risk, set \
             `[compat] mode = \"warn\"` in the config or add the build to `allowed_builds`"
        ),
        compat::Decision::AllowWithWarning(reason) => println!("WARNING: {reason}"),
        compat::Decision::Allow => {}
    }
    Ok(())
}

async fn art_set(ctx: &Context, app_id: u32, kind: AssetKind, file: PathBuf) -> Result<()> {
    let port = require_steam_port(ctx)?;
    require_compat(ctx, "artwork change")?;
    let meta = std::fs::metadata(&file)
        .with_context(|| format!("could not read image: {}", file.display()))?;
    if meta.len() > art::MAX_IMAGE_BYTES as u64 {
        bail!("image is too large (max {} bytes)", art::MAX_IMAGE_BYTES);
    }
    let bytes = std::fs::read(&file)
        .with_context(|| format!("could not read image: {}", file.display()))?;
    art::set_artwork(port, app_id, kind, &bytes).await?;
    println!("Artwork set (game {app_id}). To undo: art clear {app_id} <kind>");
    Ok(())
}

async fn art_clear(ctx: &Context, app_id: u32, kind: AssetKind) -> Result<()> {
    let port = require_steam_port(ctx)?;
    art::clear_artwork(port, app_id, kind).await?;
    println!("Custom artwork removed (game {app_id}).");
    Ok(())
}

async fn inject(ctx: &Context, file: Option<PathBuf>) -> Result<()> {
    let port = require_steam_port(ctx)?;
    require_compat(ctx, "injection")?;
    let css = match file {
        Some(path) => {
            let meta = std::fs::metadata(&path)
                .with_context(|| format!("could not read CSS file: {}", path.display()))?;
            if meta.len() > MAX_CSS_BYTES as u64 {
                bail!("CSS file is too large (max {MAX_CSS_BYTES} bytes)");
            }
            std::fs::read_to_string(&path)
                .with_context(|| format!("could not read CSS file: {}", path.display()))?
        }
        None => {
            println!("No file given; applying the test CSS: {TEST_CSS}");
            TEST_CSS.to_string()
        }
    };
    println!("Injecting CSS (Steam UI only, port {port})...");
    let reports = style::apply_to_all(port, &css).await?;
    print_reports(&reports, "applied")?;
    println!("To undo: rusteam-core uninject  (it also disappears when Steam restarts)");
    Ok(())
}

async fn uninject(ctx: &Context) -> Result<()> {
    let port = require_steam_port(ctx)?;
    let reports = style::remove_from_all(port).await?;
    print_reports(&reports, "removed")
}

/// Undoes everything RuSteam changed (used by the uninstaller). See `rusteam_core::cleanup`.
async fn cleanup(ctx: &Context) -> Result<()> {
    let steam = detect_steam(ctx).ok();
    let exe = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|dir| dir.join("rusteam.exe")));
    let steps =
        rusteam_core::cleanup::run(&ctx.config, steam.as_ref(), &ctx.state_path, exe.as_deref())
            .await;
    let mut failures = 0;
    for step in &steps {
        match &step.outcome {
            Ok(text) => println!("[ok]   {}: {text}", step.name),
            Err(text) => {
                failures += 1;
                println!("[fail] {}: {text}", step.name);
            }
        }
    }
    if failures > 0 {
        bail!("{failures} cleanup step(s) failed");
    }
    Ok(())
}

async fn run_daemon(ctx: &Context) -> Result<()> {
    // Two services (or this one plus the windowless app) would fight over the same Steam UI.
    let Some(_instance) = rusteam_core::platform::acquire_single_instance(daemon::INSTANCE_NAME)
    else {
        bail!("RuSteam is already running; stop it first (use Quit in the RUSTEAM panel in Steam)");
    };
    let steam = detect_steam(ctx)?;
    let params = daemon::Params {
        config: ctx.config.clone(),
        config_path: ctx.config_path.clone(),
        state_path: ctx.state_path.clone(),
        steam,
        autostart_exe: None,
        on_blocked: None,
    };
    info!("press Ctrl+C to stop");
    daemon::run(params, daemon::shutdown_signal()).await
}

fn print_anticheat(ctx: &Context, app_id: u32) -> Result<()> {
    use rusteam_core::anticheat::{self, AcStatus};
    let steam = detect_steam(ctx)?;
    match anticheat::find_install_dir(&steam, app_id) {
        Some(dir) => println!("Game folder  : {}", dir.display()),
        None => println!("Game folder  : not found"),
    }
    match anticheat::check_local(&steam, app_id) {
        AcStatus::Detected(kinds) => {
            let names: Vec<String> = kinds.iter().map(ToString::to_string).collect();
            println!("Anti-cheat   : DETECTED: {}", names.join(", "));
        }
        AcStatus::NoneFound => {
            println!(
                "Anti-cheat   : no known file/process signature (VAC cannot be ruled out locally)"
            )
        }
        AcStatus::Unknown(reason) => println!("Anti-cheat   : unknown ({reason})"),
    }
    Ok(())
}

fn list_themes(ctx: &Context) -> Result<()> {
    let dir = theme::themes_dir(&ctx.config_path);
    println!("Themes folder: {}", dir.display());
    let entries = theme::list(&dir)?;
    if entries.is_empty() {
        println!("No themes yet. Create a folder: <themes folder>\\<name>\\theme.css");
        return Ok(());
    }
    let picked = &ctx.config.theme;
    let active: Vec<&str> = [&picked.interface, &picked.active]
        .into_iter()
        .filter_map(|n| n.as_deref())
        .collect();
    for entry in entries {
        let marker = if active.contains(&entry.id.as_str()) {
            "*"
        } else {
            " "
        };
        match entry.meta {
            Ok(meta) if meta.name.is_empty() => println!("{marker} {}", entry.id),
            Ok(meta) => println!("{marker} {}  ({})", entry.id, meta.name),
            Err(e) => println!("{marker} {}  [INVALID: {e}]", entry.id),
        }
    }
    for name in active {
        if !theme::list(&dir)?.iter().any(|e| e.id == name) {
            println!("WARNING: the active theme '{name}' in the config was not found.");
        }
    }
    Ok(())
}

#[tokio::main]
async fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let command = parse_args(&args)?;
    if matches!(command, Command::Help) {
        println!("{USAGE}");
        return Ok(());
    }

    let config_path = Config::default_path()?;
    let config = Config::load_or_create(&config_path)?;
    logging::init(&config.general.log_level);
    let ctx = Context {
        state_path: State::path_next_to(&config_path),
        config,
        config_path,
    };

    match command {
        Command::Daemon => run_daemon(&ctx).await,
        Command::Status => print_status(&ctx),
        Command::FlagEnable => flag_enable(&ctx),
        Command::FlagDisable => flag_disable(&ctx),
        Command::Inject(file) => inject(&ctx, file).await,
        Command::Uninject => uninject(&ctx).await,
        Command::Cleanup => cleanup(&ctx).await,
        Command::Themes => list_themes(&ctx),
        Command::AntiCheat(app_id) => print_anticheat(&ctx, app_id),
        Command::ArtSet(app, kind, file) => art_set(&ctx, app, kind, file).await,
        Command::ArtClear(app, kind) => art_clear(&ctx, app, kind).await,
        Command::Help => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Command> {
        let args: Vec<String> = args.iter().map(ToString::to_string).collect();
        parse_args(&args)
    }

    #[test]
    fn no_arguments_runs_the_service() {
        assert!(matches!(parse(&[]).unwrap(), Command::Daemon));
    }

    #[test]
    fn parses_commands_with_arguments() {
        assert!(matches!(
            parse(&["inject", "a b.css"]).unwrap(),
            Command::Inject(Some(p)) if p.as_os_str() == "a b.css"
        ));
        assert!(matches!(
            parse(&["anticheat", "730"]).unwrap(),
            Command::AntiCheat(730)
        ));
        assert!(matches!(
            parse(&["art", "set", "10", "hero", "x.png"]).unwrap(),
            Command::ArtSet(10, AssetKind::Hero, _)
        ));
        assert!(matches!(parse(&["--help"]).unwrap(), Command::Help));
    }

    #[test]
    fn rejects_bad_app_ids_and_unknown_commands() {
        for bad in ["0", "-1", "abc", "4294967296", ""] {
            let err = parse(&["anticheat", bad]).err().unwrap().to_string();
            assert!(err.contains("invalid game ID"), "{bad}: {err}");
        }
        assert!(parse(&["art", "clear", "10", "bogus"]).is_err());
        let err = parse(&["flag"]).err().unwrap().to_string();
        assert!(err.contains("unknown command: flag") && err.contains("Usage:"));
        assert!(parse(&["status", "extra"]).is_err());
    }
}
