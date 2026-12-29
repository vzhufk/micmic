//! One command per row of the contract in `docs/gui/spec/design.md`, each calling
//! the library method of the same name off the UI thread.

use crate::Core;
use micmic::app::{
    AiAnswer, AiPrompt, AppError, CheckReport, Export, Finished, MixMic, SetupCheck, Sound, State, Tune,
};
use micmic::dsp::Settings;
use tauri::{AppHandle, Manager};

/// Some calls block for seconds or open devices.
async fn off_thread<T: Send + 'static>(
    name: &'static str,
    f: impl FnOnce() -> Result<T, AppError> + Send + 'static,
) -> Result<T, AppError> {
    let done = tauri::async_runtime::spawn_blocking(f)
        .await
        .unwrap_or_else(|e| Err(AppError::other(e)));
    // For walking the app in a terminal (debug builds).
    if cfg!(debug_assertions) && std::env::var_os("MICMIC_APP_TRACE").is_some() {
        match &done {
            Ok(_) => eprintln!("command {name}: ok"),
            Err(e) => eprintln!("command {name}: {e}"),
        }
    }
    done
}

macro_rules! commands {
    ($($name:ident($($arg:ident: $ty:ty),*) -> $ret:ty = |$core:ident| $call:expr;)*) => {
        $(
            #[tauri::command(rename_all = "snake_case")]
            async fn $name(state_: tauri::State<'_, Core>, $($arg: $ty),*) -> Result<$ret, AppError> {
                let $core = state_.0.clone();
                off_thread(stringify!($name), move || $call).await
            }
        )*

        pub fn handler() -> impl Fn(tauri::ipc::Invoke) -> bool + Send + Sync + 'static {
            tauri::generate_handler![$($name,)* profile_export_file, quit]
        }
    };
}

commands! {
    state() -> State = |c| c.state();
    select_mic(value: String) -> State = |c| c.select_mic(&value);
    select_profile(value: String) -> State = |c| c.select_profile(&value);
    select_output(value: String) -> State = |c| c.select_output(&value);
    select_phones(value: String) -> State = |c| c.select_phones(&value);
    set_mute(on: bool) -> State = |c| c.set_mute(on);
    set_hear(on: bool) -> State = |c| c.set_hear(on);
    set_hear_level(db: f32) -> State = |c| c.set_hear_level(db);
    save() -> State = |c| c.save();
    discard() -> State = |c| c.discard();
    start() -> State = |c| c.start();
    mix_set(name: String, mics: Vec<MixMic>) -> State = |c| c.mix_set(&name, &mics);
    sound_get(layer: String) -> Sound = |c| c.sound_get(&layer);
    sound_set(layer: String, settings: Settings) -> Sound = |c| c.sound_set(&layer, settings);
    sound_reset(layer: String) -> Sound = |c| c.sound_reset(&layer);
    spectrum() -> Vec<f32> = |c| c.spectrum();
    profile_new(name: String, from: String) -> State = |c| c.profile_new(&name, &from);
    profile_save(name: String, layer: String) -> State = |c| c.profile_save(&name, &layer);
    profile_import(json: String) -> State = |c| c.profile_import(&json);
    profile_delete(id: String) -> State = |c| c.profile_delete(&id);
    profile_export() -> Export = |c| c.profile_export();
    open_login_items() -> () = |c| c.open_login_items();
    setup_check() -> SetupCheck = |c| c.setup_check();
    setup_goto(step: String) -> State = |c| c.setup_goto(&step);
    driver_install() -> () = |c| c.driver_install();
    driver_page() -> () = |c| c.driver_page();
    permission_request() -> () = |c| c.permission_request();
    open_sound_settings() -> () = |c| c.open_sound_settings();
    restart_computer() -> () = |c| c.restart_computer();
    stop_other() -> () = |c| c.stop_other();
    config_reset() -> () = |c| c.config_reset();
    config_open() -> () = |c| c.config_open();
    show_log() -> () = |c| c.show_log();
    login_set(on: bool) -> State = |c| c.login_set(on);
    adaptive_set(on: bool) -> State = |c| c.adaptive_set(on);
    setup_finish() -> Finished = |c| c.setup_finish();
    set_language(code: Option<String>) -> State = |c| c.set_language(code.as_deref());
    check() -> CheckReport = |c| c.check();
    tune_start() -> Tune = |c| c.tune_start();
    tune_state() -> Tune = |c| c.tune_state();
    tune_room() -> Tune = |c| c.tune_room();
    tune_line(index: usize) -> Tune = |c| c.tune_line(index);
    tune_continue() -> Tune = |c| c.tune_continue();
    tune_extra(picked: Vec<usize>) -> Tune = |c| c.tune_extra(&picked);
    tune_analyse() -> Tune = |c| c.tune_analyse();
    tune_play(which: String) -> () = |c| c.tune_play(&which);
    tune_apply(which: String) -> Tune = |c| c.tune_apply(&which);
    tune_name(name: String) -> State = |c| c.tune_name(&name);
    tune_undo() -> Tune = |c| c.tune_undo();
    tune_cancel() -> State = |c| c.tune_cancel();
    ai_prompt() -> AiPrompt = |c| c.ai_prompt();
    ai_read(text: String) -> AiAnswer = |c| c.ai_read(&text);
}

/// `profile_export` written to the Downloads folder (the simulated computer's when
/// there is one). `filename` in the answer is where it went.
#[tauri::command]
async fn profile_export_file(app: AppHandle, state_: tauri::State<'_, Core>) -> Result<Export, AppError> {
    let core = state_.0.clone();
    off_thread("profile_export_file", move || {
        let dir = match micmic::simulated() {
            Some(sim) => sim.join("Downloads"),
            None => app.path().download_dir().map_err(AppError::other)?,
        };
        let mut export = core.profile_export()?;
        export.filename = format!("Downloads/{}", crate::export::save(&dir, &export)?);
        Ok(export)
    })
    .await
}

/// The window's close button only hides it; this is the page's "Quit".
#[tauri::command]
fn quit(app: AppHandle) {
    crate::window::remember(&app);
    app.exit(0);
}
