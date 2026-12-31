//! Steam's own settings that the panel changes (launch options, news popups): the previous values
//! are kept in `state.toml` so `cleanup` can put them back.

use std::path::Path;

use rusteam_injector::art;
use serde_json::Value;

use crate::state::State;

/// `options` with `flag` added or removed; everything else is kept byte for byte.
pub fn with_flag(options: &str, flag: &str, on: bool) -> String {
    let present = options.split(' ').any(|t| t == flag);
    match (on, present) {
        (true, false) => format!("{options} {flag}").trim().to_string(),
        (false, true) => {
            let kept: Vec<&str> = options.split(' ').filter(|t| *t != flag).collect();
            kept.join(" ").trim().to_string()
        }
        _ => options.to_string(),
    }
}

async fn eval(port: u16, script: &str) -> Result<Value, String> {
    art::eval_in_steam_ui(port, script)
        .await
        .map_err(|e| e.to_string())
}

pub async fn read_launch_options(port: u16, app_id: u32) -> Result<String, String> {
    let script = format!(
        "new Promise((res) => {{ let h; const done = (v) => {{ res(v); setTimeout(() => h && h.unregister(), 0); }}; \
         h = SteamClient.Apps.RegisterForAppDetails({app_id}, (d) => done(typeof d.strLaunchOptions === 'string' ? d.strLaunchOptions : null)); \
         setTimeout(() => done(null), 3000); }})"
    );
    // An unreadable value must never be treated as empty: writing would erase the user's options.
    eval(port, &script)
        .await?
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| "launch_unreadable".to_string())
}

pub async fn write_launch_options(port: u16, app_id: u32, options: &str) -> Result<(), String> {
    let quoted = Value::from(options).to_string();
    eval(
        port,
        &format!("SteamClient.Apps.SetAppLaunchOptions({app_id}, {quoted})"),
    )
    .await
    .map(drop)
}

pub async fn write_popups(port: u16, enabled: bool) -> Result<(), String> {
    eval(
        port,
        &format!("settingsStore.GetClientSetting('enable_marketing_messages')[1]({enabled})"),
    )
    .await
    .map(drop)
}

/// Records a flag change before it is made. Going back to the original value forgets the record,
/// so `cleanup` does not override what the user later sets in Steam.
pub fn remember_flag(state: &mut State, app_id: u32, flag: &str, was_on: bool, on: bool) {
    let app = app_id.to_string();
    let flags = state.launch_flags_before.entry(app.clone()).or_default();
    if *flags.entry(flag.to_string()).or_insert(was_on) == on {
        flags.remove(flag);
    }
    if flags.is_empty() {
        state.launch_flags_before.remove(&app);
    }
}

pub fn remember_popups(state: &mut State, was: bool, enabled: bool) {
    if *state.popups_before.get_or_insert(was) == enabled {
        state.popups_before = None;
    }
}

pub fn has_changes(state: &State) -> bool {
    !state.launch_flags_before.is_empty() || state.popups_before.is_some()
}

/// Puts every recorded value back. What could not be restored stays recorded.
/// Returns how many were restored and the first error.
pub async fn restore(port: u16, state_path: &Path) -> Result<(usize, Option<String>), String> {
    let state = State::load(state_path).map_err(|e| e.to_string())?;
    let mut apps_done = Vec::new();
    let mut popups_done = false;
    let mut restored = 0;
    let mut error = None;
    for (app, flags) in state.launch_flags_before.clone() {
        let result = async {
            let app_id: u32 = app.parse().map_err(|_| format!("bad app ID: {app}"))?;
            let current = read_launch_options(port, app_id).await?;
            let wanted = flags.iter().fold(current.clone(), |options, (flag, on)| {
                with_flag(&options, flag, *on)
            });
            if wanted != current {
                write_launch_options(port, app_id, &wanted).await?;
            }
            Ok::<_, String>(())
        }
        .await;
        match result {
            Ok(()) => {
                apps_done.push(app);
                restored += 1;
            }
            Err(e) => error = error.or(Some(e)),
        }
    }
    if let Some(enabled) = state.popups_before {
        match write_popups(port, enabled).await {
            Ok(()) => {
                popups_done = true;
                restored += 1;
            }
            Err(e) => error = error.or(Some(e)),
        }
    }
    State::update(state_path, |now| {
        now.launch_flags_before
            .retain(|app, _| !apps_done.contains(app));
        if popups_done {
            now.popups_before = None;
        }
    })
    .map_err(|e| e.to_string())?;
    Ok((restored, error))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launch_flags_keep_the_rest_of_the_options() {
        let own = "DXVK=1 %command% -w \"a  b\"";
        let added = with_flag(own, "-novid", true);
        assert_eq!(added, format!("{own} -novid"));
        assert_eq!(with_flag(&added, "-novid", true), added);
        assert_eq!(with_flag(&added, "-novid", false), own);
        assert_eq!(with_flag("", "-console", true), "-console");
        assert_eq!(with_flag("-consoles", "-console", false), "-consoles");
    }

    #[test]
    fn the_first_value_is_kept_until_it_is_set_back() {
        let mut state = State::default();
        remember_flag(&mut state, 10, "-novid", false, true);
        remember_flag(&mut state, 10, "-console", true, false);
        assert!(!state.launch_flags_before["10"]["-novid"]);
        remember_flag(&mut state, 10, "-novid", true, false);
        remember_flag(&mut state, 10, "-console", false, true);
        remember_popups(&mut state, true, false);
        remember_popups(&mut state, false, true);
        assert!(!has_changes(&state));
    }

    #[test]
    fn records_survive_a_save() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.toml");
        let mut state = State {
            series_collections: vec!["a".into()],
            ..State::default()
        };
        remember_flag(&mut state, 730, "-novid", false, true);
        remember_popups(&mut state, true, false);
        state.save(&path).unwrap();
        assert_eq!(State::load(&path).unwrap(), state);
    }
}
