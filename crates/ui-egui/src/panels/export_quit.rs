//! The question before the app quits while an export runs. Automation ids: `export.quit.ok`, `export.quit.cancel`.

use craft::ui::dialog::{DialogResult, PromptChoice, StandardPrompt};
use filmcraft_engine::export_tools::{exports_running, stop_exports_and_wait};

use crate::FilmcraftApp;

/// How long quitting waits for the stopped exports to take their unfinished files away.
const STOP_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

/// The window is asked to close: while an export runs, asks first whether to stop it. False when none does.
pub(crate) fn hold(app: &mut FilmcraftApp, ctx: &egui::Context) -> bool {
    let Some(running) = exports_running(&app.session) else { return false };
    let host = super::dialogs::host(ctx);
    if app.export_quit_prompt.is_some_and(|id| host.with(|h| h.get_by_id::<StandardPrompt>(id).is_some())) {
        return true;
    }
    let (name, percent) = (running.name, (running.share.clamp(0.0, 1.0) * 100.0).round() as u32);
    let prompt = StandardPrompt::custom(tlf!("{name}: {percent} % done.", name = name, percent = percent))
        .title(tl!("An export is running. Quit and stop it?"))
        .button(PromptChoice::Proceed, tl!("Stop and Quit"))
        .button(PromptChoice::Cancel, tl!("Keep Exporting"))
        .default_choice(PromptChoice::Cancel)
        .automation_key("export.quit")
        .instance("export.quit");
    app.export_quit_prompt = Some(host.with(|h| h.open(prompt)));
    ctx.request_repaint();
    true
}

/// Act on the answer. The question closes with the last export: then there is nothing to stop, and the app stays until
/// it is asked to quit again.
pub(crate) fn poll(app: &mut FilmcraftApp, ctx: &egui::Context) {
    let Some(id) = app.export_quit_prompt else { return };
    let host = super::dialogs::host(ctx);
    if let Some(answer) = host.with(|h| h.take_by_id::<StandardPrompt>(id)) {
        app.export_quit_prompt = None;
        if matches!(answer, DialogResult::Ok(answer) if answer.choice == PromptChoice::Proceed) {
            if !stop_exports_and_wait(&mut app.session, STOP_WAIT) {
                log::warn!("quitting with an export that has not stopped yet");
            }
            // on to what every quit asks
            super::save_prompts::quit(app, ctx);
        }
    } else if exports_running(&app.session).is_none() {
        host.with(|h| {
            h.close_by_id(id);
        });
        app.export_quit_prompt = None;
    } else {
        // the export may end with no input to repaint for
        ctx.request_repaint_after(std::time::Duration::from_millis(200));
    }
}
