//! macOS app menu: Tauri's default menu plus "Settings…" (⌘,) and "Check for Updates…" under the app name. A click is forwarded to
//! the UI as `app://menu` with the item id. Other platforms keep no menu bar.

use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::{AppHandle, Emitter};

const SETTINGS: &str = "settings";
const CHECK_UPDATES: &str = "check-updates";

pub fn install(app: &AppHandle) -> tauri::Result<()> {
    let menu = Menu::default(app)?;
    if let Some(app_menu) = menu.items()?.first().and_then(|item| item.as_submenu()) {
        // Position 2: below "About" and its separator
        app_menu.insert_items(
            &[
                &MenuItem::with_id(app, SETTINGS, "Settings…", true, Some("CmdOrCtrl+,"))?,
                &MenuItem::with_id(app, CHECK_UPDATES, "Check for Updates…", true, None::<&str>)?,
                &PredefinedMenuItem::separator(app)?,
            ],
            2,
        )?;
    }
    app.set_menu(menu)?;
    app.on_menu_event(|app, event| {
        let id = event.id().as_ref();
        if id == SETTINGS || id == CHECK_UPDATES {
            let _ = app.emit("app://menu", id);
        }
    });
    Ok(())
}
