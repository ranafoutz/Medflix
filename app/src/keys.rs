//! Alt+Entrée. WebView2 garde pour lui les touches tapées avec Alt : la page n'en voit rien.
//! Son signal officiel (AcceleratorKeyPressed) les donne au logiciel.

/// Lance `action` à chaque Alt+Entrée tapé dans cette page (une fois par appui).
#[cfg(windows)]
pub fn on_alt_enter(page: &tauri::Webview, action: impl Fn() + Send + Sync + 'static) {
    use std::sync::Arc;
    use webview2_com::AcceleratorKeyPressedEventHandler;
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_KEY_EVENT_KIND, COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN, COREWEBVIEW2_PHYSICAL_KEY_STATUS,
    };
    const ENTER: u32 = 13;
    let action = Arc::new(action);
    let _ = page.with_webview(move |view| {
        let handler = AcceleratorKeyPressedEventHandler::create(Box::new(move |_, args| {
            let Some(args) = args else { return Ok(()) };
            let mut kind = COREWEBVIEW2_KEY_EVENT_KIND::default();
            let mut key = 0u32;
            let mut status = COREWEBVIEW2_PHYSICAL_KEY_STATUS::default();
            unsafe {
                args.KeyEventKind(&mut kind)?;
                args.VirtualKey(&mut key)?;
                args.PhysicalKeyStatus(&mut status)?;
                if kind != COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN || key != ENTER {
                    return Ok(());
                }
                args.SetHandled(true)?;
            }
            // Touche gardée enfoncée : une seule fois. Hors de ce fil, que WebView2 attend.
            if !status.WasKeyDown.as_bool() {
                let action = action.clone();
                std::thread::spawn(move || action());
            }
            Ok(())
        }));
        let mut token = 0i64;
        let _ = unsafe { view.controller().add_AcceleratorKeyPressed(&handler, &mut token) };
    });
}

/// Ailleurs que sous Windows (essais), la page reçoit la touche elle-même.
#[cfg(not(windows))]
pub fn on_alt_enter(_page: &tauri::Webview, _action: impl Fn() + Send + Sync + 'static) {}
