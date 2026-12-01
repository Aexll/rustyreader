//! Raccourci clavier global (Ctrl+Espace par défaut) : lit le texte sélectionné
//! dans n'importe quelle application, ou à défaut le contenu du presse-papiers.
//!
//! Principe : quand le raccourci est pressé, on attend que l'utilisateur relâche
//! les touches, on simule Ctrl+C (Cmd+C sur Mac) dans l'application au premier
//! plan, puis on lit le presse-papiers. Son contenu d'origine est remis en place.
//!
//! Sous Linux (X11), le texte sélectionné est directement disponible dans la
//! sélection « primaire » : pas besoin de simuler Ctrl+C.

use eframe::egui;

/// Combinaison décrite sous forme de texte, ex. « Ctrl+Shift+KeyR ».
/// La touche suit les noms W3C (`KeyA`, `Digit1`, `Space`, `F1`…).
pub const DEFAULT: &str = "Ctrl+Space";

/// Résultat d'un appui sur le raccourci.
pub enum Captured {
    Selection(String),
    Clipboard(String),
    Nothing,
}

#[derive(Default, Clone, Copy, PartialEq)]
struct Mods {
    ctrl: bool,
    alt: bool,
    shift: bool,
    cmd: bool,
}

fn split(spec: &str) -> Option<(Mods, &str)> {
    let mut mods = Mods::default();
    let mut parts: Vec<&str> = spec.split('+').map(str::trim).collect();
    let key = parts.pop().filter(|k| !k.is_empty())?;
    for p in parts {
        match p.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => mods.ctrl = true,
            "alt" | "option" => mods.alt = true,
            "shift" => mods.shift = true,
            "cmd" | "super" | "meta" | "win" => mods.cmd = true,
            _ => return None,
        }
    }
    Some((mods, key))
}

/// Libellé lisible : « Ctrl+Espace », « Alt+Maj+R »…
pub fn display(spec: &str) -> String {
    let Some((m, key)) = split(spec) else { return spec.to_owned() };
    let mut out: Vec<String> = Vec::new();
    if m.ctrl {
        out.push("Ctrl".into());
    }
    if m.alt {
        out.push(if cfg!(target_os = "macos") { "Option" } else { "Alt" }.into());
    }
    if m.shift {
        out.push("Maj".into());
    }
    if m.cmd {
        let cmd = if cfg!(target_os = "macos") {
            "Cmd"
        } else if cfg!(windows) {
            "Win"
        } else {
            "Super"
        };
        out.push(cmd.into());
    }
    let k = if let Some(l) = key.strip_prefix("Key") {
        l.to_owned()
    } else if let Some(d) = key.strip_prefix("Digit") {
        d.to_owned()
    } else {
        match key {
            "Space" => "Espace",
            "Enter" => "Entrée",
            "Tab" => "Tab",
            "Insert" => "Inser",
            "Home" => "Début",
            "End" => "Fin",
            "PageUp" => "Page↑",
            "PageDown" => "Page↓",
            "ArrowUp" => "↑",
            "ArrowDown" => "↓",
            "ArrowLeft" => "←",
            "ArrowRight" => "→",
            other => other,
        }
        .to_owned()
    };
    out.push(k);
    out.join("+")
}

/// Combinaison tapée dans les réglages → description, si elle est utilisable
/// comme raccourci global (il faut un modificateur, sauf pour les touches F).
pub fn from_egui(key: egui::Key, m: egui::Modifiers) -> Result<String, String> {
    use egui::Key as K;
    let name = key.name();
    let code = match key {
        K::Space => "Space".to_owned(),
        K::Enter => "Enter".to_owned(),
        K::Tab => "Tab".to_owned(),
        K::Insert => "Insert".to_owned(),
        K::Home => "Home".to_owned(),
        K::End => "End".to_owned(),
        K::PageUp => "PageUp".to_owned(),
        K::PageDown => "PageDown".to_owned(),
        K::ArrowUp => "ArrowUp".to_owned(),
        K::ArrowDown => "ArrowDown".to_owned(),
        K::ArrowLeft => "ArrowLeft".to_owned(),
        K::ArrowRight => "ArrowRight".to_owned(),
        _ if name.len() == 1 && name.as_bytes()[0].is_ascii_uppercase() => format!("Key{name}"),
        _ if name.len() == 1 && name.as_bytes()[0].is_ascii_digit() => format!("Digit{name}"),
        _ if name.starts_with('F') && name[1..].parse::<u8>().is_ok_and(|n| (1..=24).contains(&n)) => {
            name.to_owned()
        }
        _ => return Err(format!("La touche « {name} » ne peut pas servir de raccourci.")),
    };
    let mods = Mods {
        ctrl: m.ctrl,
        alt: m.alt,
        shift: m.shift,
        cmd: m.mac_cmd,
    };
    let function_key = code.starts_with('F') && code.len() <= 3;
    if !(mods.ctrl || mods.alt || mods.cmd || function_key) {
        return Err("Ajoutez Ctrl, Alt ou Cmd à la touche (sauf pour les touches F1 à F24).".to_owned());
    }
    let mut spec = String::new();
    for (on, n) in [(mods.ctrl, "Ctrl"), (mods.alt, "Alt"), (mods.shift, "Shift"), (mods.cmd, "Cmd")] {
        if on {
            spec.push_str(n);
            spec.push('+');
        }
    }
    spec.push_str(&code);
    Ok(spec)
}

pub use imp::GlobalShortcut;

// ---------------------------------------------------------------------------
// Windows, macOS et Linux (X11)

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
mod imp {
    use std::str::FromStr;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::{Receiver, channel};
    #[cfg(any(windows, target_os = "macos"))]
    use std::thread::sleep;
    #[cfg(any(windows, target_os = "macos"))]
    use std::time::{Duration, Instant};

    use eframe::egui;
    use global_hotkey::hotkey::{Code, HotKey, Modifiers};
    use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};

    use super::{Captured, split};

    pub struct GlobalShortcut {
        manager: GlobalHotKeyManager,
        current: Option<HotKey>,
        rx: Receiver<Captured>,
    }

    impl GlobalShortcut {
        /// À appeler depuis le fil principal (exigence de macOS).
        /// `window` : la fenêtre de FastRead (HWND sous Windows, identifiant X11
        /// sous Linux), à ramener au premier plan.
        pub fn new(ctx: &egui::Context, window: Option<isize>) -> Result<Self, String> {
            // sous Wayland, X11 ne voit pas les touches tapées dans les autres applications
            #[cfg(target_os = "linux")]
            if std::env::var_os("WAYLAND_DISPLAY").is_some()
                || std::env::var("XDG_SESSION_TYPE").is_ok_and(|t| t == "wayland")
            {
                return Err("Le raccourci global n'est pas disponible sous Wayland : \
                            ouvrez une session X11 (« Ubuntu sur Xorg »…)."
                    .to_owned());
            }
            let manager = GlobalHotKeyManager::new()
                .map_err(|e| format!("Raccourci global indisponible : {e}"))?;
            let (tx, rx) = channel();
            let busy = Arc::new(AtomicBool::new(false));
            let ctx = ctx.clone();
            GlobalHotKeyEvent::set_event_handler(Some(move |event: GlobalHotKeyEvent| {
                if event.state != HotKeyState::Pressed || busy.swap(true, Ordering::SeqCst) {
                    return;
                }
                let (tx, ctx, busy) = (tx.clone(), ctx.clone(), busy.clone());
                std::thread::spawn(move || {
                    let captured = capture();
                    let _ = tx.send(captured);
                    bring_to_front(&ctx, window);
                    ctx.request_repaint();
                    busy.store(false, Ordering::SeqCst);
                });
            }));
            Ok(GlobalShortcut {
                manager,
                current: None,
                rx,
            })
        }

        /// Remplace le raccourci actif. En cas d'échec, plus aucun n'est actif.
        pub fn set(&mut self, spec: &str) -> Result<(), String> {
            self.suspend();
            let hotkey = to_hotkey(spec).ok_or_else(|| format!("Raccourci « {spec} » invalide."))?;
            self.manager.register(hotkey).map_err(|_| {
                format!(
                    "{} est déjà utilisé par une autre application : choisissez-en un autre.",
                    super::display(spec)
                )
            })?;
            self.current = Some(hotkey);
            Ok(())
        }

        /// Désactive le raccourci (pendant qu'on en enregistre un nouveau).
        pub fn suspend(&mut self) {
            if let Some(h) = self.current.take() {
                let _ = self.manager.unregister(h);
            }
        }

        pub fn try_recv(&self) -> Option<Captured> {
            self.rx.try_recv().ok()
        }
    }

    fn to_hotkey(spec: &str) -> Option<HotKey> {
        let (m, key) = split(spec)?;
        let mut mods = Modifiers::empty();
        mods.set(Modifiers::CONTROL, m.ctrl);
        mods.set(Modifiers::ALT, m.alt);
        mods.set(Modifiers::SHIFT, m.shift);
        mods.set(Modifiers::META, m.cmd);
        let code = Code::from_str(key).ok()?;
        Some(HotKey::new(Some(mods), code))
    }

    /// Sous Linux : la sélection primaire, à défaut le presse-papiers.
    #[cfg(target_os = "linux")]
    fn capture() -> Captured {
        use arboard::{GetExtLinux, LinuxClipboardKind};
        let Ok(mut clipboard) = arboard::Clipboard::new() else {
            return Captured::Nothing;
        };
        let non_empty = |t: Result<String, arboard::Error>| t.ok().filter(|t| !t.trim().is_empty());
        if let Some(s) = non_empty(clipboard.get().clipboard(LinuxClipboardKind::Primary).text()) {
            return Captured::Selection(s);
        }
        match non_empty(clipboard.get_text()) {
            Some(c) => Captured::Clipboard(c),
            None => Captured::Nothing,
        }
    }

    /// Copie la sélection de l'application au premier plan et la renvoie ;
    /// à défaut, renvoie le contenu du presse-papiers.
    #[cfg(any(windows, target_os = "macos"))]
    fn capture() -> Captured {
        wait_keys_released();
        let Ok(mut clipboard) = arboard::Clipboard::new() else {
            return Captured::Nothing;
        };
        let previous = clipboard.get_text().ok().filter(|t| !t.trim().is_empty());
        // on vide le presse-papiers pour savoir si la copie a réellement eu lieu
        // (s'il contient autre chose que du texte, une image par ex., on n'y touche pas)
        if previous.is_some() {
            let _ = clipboard.clear();
        }
        send_copy();

        let deadline = Instant::now() + Duration::from_millis(700);
        let mut selection = None;
        while Instant::now() < deadline {
            sleep(Duration::from_millis(25));
            if let Ok(t) = clipboard.get_text()
                && !t.trim().is_empty()
            {
                selection = Some(t);
                break;
            }
        }
        if let Some(prev) = &previous {
            let _ = clipboard.set_text(prev.clone());
        }
        match (selection, previous) {
            (Some(s), _) => Captured::Selection(s),
            (None, Some(p)) => Captured::Clipboard(p),
            (None, None) => Captured::Nothing,
        }
    }

    /// Ramène FastRead au premier plan.
    ///
    /// Windows refuse souvent qu'un programme en arrière-plan prenne le
    /// premier plan : on s'attache donc à la file d'entrée de la fenêtre
    /// active (ce qui nous en donne le droit), et en dernier recours on
    /// simule un appui sur Alt, comme le fait winit.
    #[cfg(windows)]
    fn bring_to_front(_ctx: &egui::Context, window: Option<isize>) {
        use windows_sys::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
            KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, VK_MENU, keybd_event,
        };
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            BringWindowToTop, GetForegroundWindow, GetWindowThreadProcessId, HWND_NOTOPMOST,
            HWND_TOPMOST, IsIconic, SW_RESTORE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW,
            SetForegroundWindow, SetWindowPos, ShowWindow,
        };
        let Some(hwnd) = window else { return };
        let hwnd = hwnd as windows_sys::Win32::Foundation::HWND;
        unsafe {
            if IsIconic(hwnd) != 0 {
                ShowWindow(hwnd, SW_RESTORE);
            }
            let foreground = GetForegroundWindow();
            if foreground == hwnd {
                return;
            }
            let me = GetCurrentThreadId();
            let other = GetWindowThreadProcessId(foreground, std::ptr::null_mut());
            let attached = other != 0 && other != me && AttachThreadInput(me, other, 1) != 0;

            let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW;
            SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, 0, 0, flags);
            SetWindowPos(hwnd, HWND_NOTOPMOST, 0, 0, 0, 0, flags);
            BringWindowToTop(hwnd);
            SetForegroundWindow(hwnd);

            if GetForegroundWindow() != hwnd {
                keybd_event(VK_MENU as u8, 0, KEYEVENTF_EXTENDEDKEY, 0);
                keybd_event(VK_MENU as u8, 0, KEYEVENTF_EXTENDEDKEY | KEYEVENTF_KEYUP, 0);
                SetForegroundWindow(hwnd);
            }
            if attached {
                AttachThreadInput(me, other, 0);
            }
        }
    }

    #[cfg(target_os = "macos")]
    fn bring_to_front(ctx: &egui::Context, _window: Option<isize>) {
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
    }

    /// Ramène FastRead au premier plan sous X11.
    ///
    /// winit demande l'activation en tant qu'« application », ce que le
    /// gestionnaire de fenêtres (GNOME notamment) refuse souvent : on l'envoie
    /// ici en tant que « pager », comme le ferait la barre des tâches.
    #[cfg(target_os = "linux")]
    fn bring_to_front(ctx: &egui::Context, window: Option<isize>) {
        use x11rb::connection::Connection;
        use x11rb::protocol::xproto::{ClientMessageEvent, ConnectionExt, EventMask, MapState};
        let raised = window.is_some_and(|w| {
            let w = w as u32;
            let Ok((conn, screen)) = x11rb::connect(None) else { return false };
            let root = conn.setup().roots[screen].root;
            let Some(atom) = conn
                .intern_atom(false, b"_NET_ACTIVE_WINDOW")
                .ok()
                .and_then(|c| c.reply().ok())
                .map(|r| r.atom)
            else {
                return false;
            };
            // fenêtre réduite : on la réaffiche
            if conn
                .get_window_attributes(w)
                .ok()
                .and_then(|c| c.reply().ok())
                .is_some_and(|a| a.map_state != MapState::VIEWABLE)
            {
                let _ = conn.map_window(w);
            }
            // source 2 = pager ; horodatage 0 = « maintenant »
            let event = ClientMessageEvent::new(32, w, atom, [2u32, 0, 0, 0, 0]);
            let mask = EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY;
            conn.send_event(false, root, mask, event).is_ok() && conn.flush().is_ok()
        });
        if !raised {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
    }

    /// Simule Ctrl+C (Cmd+C sur Mac).
    #[cfg(any(windows, target_os = "macos"))]
    fn send_copy() {
        use enigo::{Direction, Enigo, Key, Keyboard, Settings};
        let Ok(mut enigo) = Enigo::new(&Settings::default()) else { return };
        #[cfg(windows)]
        let (modifier, c) = (Key::Control, Key::Other(0x43)); // VK_C
        #[cfg(target_os = "macos")]
        let (modifier, c) = (Key::Meta, Key::Other(8)); // kVK_ANSI_C
        let _ = enigo.key(modifier, Direction::Press);
        let _ = enigo.key(c, Direction::Click);
        let _ = enigo.key(modifier, Direction::Release);
    }

    /// Attend que l'utilisateur ait relâché le raccourci : sinon, une touche
    /// encore enfoncée (Alt, Maj…) transformerait notre Ctrl+C en autre chose.
    #[cfg(windows)]
    fn wait_keys_released() {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
        let deadline = Instant::now() + Duration::from_millis(1500);
        while Instant::now() < deadline {
            // 0x01–0x06 : boutons de souris, ignorés
            let held = (0x08..=0xFE).any(|vk| unsafe { GetAsyncKeyState(vk) } as u16 & 0x8000 != 0);
            if !held {
                break;
            }
            sleep(Duration::from_millis(15));
        }
        sleep(Duration::from_millis(30));
    }

    /// Sur Mac, les touches simulées ignorent les modificateurs physiques
    /// (`independent_of_keyboard_state`) : il suffit d'attendre un court instant.
    #[cfg(target_os = "macos")]
    fn wait_keys_released() {
        #[link(name = "CoreGraphics", kind = "framework")]
        unsafe extern "C" {
            fn CGEventSourceFlagsState(state_id: i32) -> u64;
        }
        const HID_SYSTEM_STATE: i32 = 1;
        const MODIFIERS: u64 = 0x0002_0000 | 0x0004_0000 | 0x0008_0000 | 0x0010_0000;
        let deadline = Instant::now() + Duration::from_millis(1500);
        while Instant::now() < deadline {
            if unsafe { CGEventSourceFlagsState(HID_SYSTEM_STATE) } & MODIFIERS == 0 {
                break;
            }
            sleep(Duration::from_millis(15));
        }
        sleep(Duration::from_millis(30));
    }
}

// ---------------------------------------------------------------------------
// Autres systèmes : pas de raccourci global

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
mod imp {
    use super::Captured;
    use eframe::egui;

    pub struct GlobalShortcut;

    impl GlobalShortcut {
        pub fn new(_ctx: &egui::Context, _window: Option<isize>) -> Result<Self, String> {
            Err("Le raccourci global n'est pas disponible sur ce système.".to_owned())
        }
        pub fn set(&mut self, _spec: &str) -> Result<(), String> {
            Ok(())
        }
        pub fn suspend(&mut self) {}
        pub fn try_recv(&self) -> Option<Captured> {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn specs() {
        assert_eq!(display(DEFAULT), "Ctrl+Espace");
        assert_eq!(display("Ctrl+Shift+KeyR"), "Ctrl+Maj+R");
        let m = egui::Modifiers { alt: true, ..Default::default() };
        assert_eq!(from_egui(egui::Key::R, m).unwrap(), "Alt+KeyR");
        assert_eq!(from_egui(egui::Key::F8, egui::Modifiers::NONE).unwrap(), "F8");
        assert!(from_egui(egui::Key::R, egui::Modifiers::NONE).is_err());
        assert_eq!(from_egui(egui::Key::Num5, egui::Modifiers::CTRL).unwrap(), "Ctrl+Digit5");
    }
}
