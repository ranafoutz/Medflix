//! Son de l'ordinateur, réglé depuis la télécommande : mêmes touches que « volume + » et
//! « volume - » d'un clavier. Vaut pour le film, VLC et les bandes-annonces, et Windows
//! montre le niveau à l'écran.

/// Un appui vaut 2 % ; négatif : baisser.
pub fn press(steps: i32) {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
            keybd_event, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, VK_VOLUME_DOWN, VK_VOLUME_UP,
        };
        let key = if steps > 0 { VK_VOLUME_UP } else { VK_VOLUME_DOWN } as u8;
        for _ in 0..steps.unsigned_abs().min(10) {
            // SAFETY : simples valeurs, aucune mémoire partagée.
            unsafe {
                keybd_event(key, 0, KEYEVENTF_EXTENDEDKEY, 0);
                keybd_event(key, 0, KEYEVENTF_EXTENDEDKEY | KEYEVENTF_KEYUP, 0);
            }
        }
    }
    #[cfg(not(windows))]
    let _ = steps;
}

#[cfg(all(test, windows))]
mod tests {
    use std::time::{Duration, Instant};
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey, VK_VOLUME_DOWN, VK_VOLUME_UP};
    use windows_sys::Win32::UI::WindowsAndMessaging::{PeekMessageW, MSG, PM_REMOVE, WM_HOTKEY};

    /// Les touches arrivent bien à Windows : le robot de GitHub n'a pas de carte son.
    #[test]
    #[ignore = "envoie des touches à Windows"]
    fn touches_de_volume_recues_par_windows() {
        let none = std::ptr::null_mut();
        // SAFETY : raccourcis de ce fil, retirés à la fin.
        let heard = unsafe {
            assert!(RegisterHotKey(none, 1, 0, VK_VOLUME_UP as u32) != 0);
            assert!(RegisterHotKey(none, 2, 0, VK_VOLUME_DOWN as u32) != 0);
            super::press(2);
            super::press(-3);
            super::press(0);
            let mut heard = Vec::new();
            let begun = Instant::now();
            while heard.len() < 5 && begun.elapsed() < Duration::from_secs(5) {
                let mut m: MSG = std::mem::zeroed();
                while PeekMessageW(&mut m, none, WM_HOTKEY, WM_HOTKEY, PM_REMOVE) != 0 {
                    heard.push(m.wParam);
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            UnregisterHotKey(none, 1);
            UnregisterHotKey(none, 2);
            heard
        };
        println!("::notice::Touches de volume reçues : {heard:?}");
        assert_eq!(heard, [1, 1, 2, 2, 2]);
    }
}
