//! Interface : lecteur RSVP (mot par mot) en mode sombre.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::Arc;
use std::time::Duration;

use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, FontFamily, FontId, Frame, Key, Layout, Margin,
    Modifiers, Pos2, Rect, RichText, Sense, Stroke, TextStyle, UiBuilder, Vec2, pos2, vec2,
};
use serde::{Deserialize, Serialize};

use crate::book::{Book, Voice};
use crate::dialogue::{NARRATOR, VOICE_A, VOICE_B};
use crate::shortcut::{self, Captured, GlobalShortcut};
use crate::source;

// ---------------------------------------------------------------------------
// Couleurs

const BG: Color32 = Color32::from_rgb(0x11, 0x12, 0x15);
const PANEL: Color32 = Color32::from_rgb(0x1a, 0x1c, 0x21);
const TEXT: Color32 = Color32::from_rgb(0xEC, 0xEA, 0xE6);
const DIM: Color32 = Color32::from_rgb(0x8C, 0x91, 0x9A);
const FAINT: Color32 = Color32::from_rgb(0x33, 0x37, 0x3f);
const GUIDE: Color32 = Color32::from_rgb(0x55, 0x5a, 0x64);
const RED: Color32 = Color32::from_rgb(0xFF, 0x4B, 0x3E);
const ACCENT: Color32 = Color32::from_rgb(0x6C, 0xB6, 0xFF);
const HIGHLIGHT_BG: Color32 = Color32::from_rgb(0x2B, 0x3F, 0x5C);
const HEADING: Color32 = Color32::from_rgb(0xF6, 0xF1, 0xE7);
const SPEECH_UNKNOWN: Color32 = Color32::from_rgb(0xB9, 0xC3, 0xD6);
const VOICE_A_COLOR: Color32 = Color32::from_rgb(0x9C, 0xB8, 0xDB);
const VOICE_B_COLOR: Color32 = Color32::from_rgb(0xD8, 0xBE, 0x9C);
const NARRATOR_COLOR: Color32 = Color32::from_rgb(0xD5, 0xD5, 0xD5);

/// Couleurs des personnages (aucune proche du rouge de la lettre de fixation).
const PALETTE: [Color32; 10] = [
    Color32::from_rgb(0x6C, 0xB6, 0xFF), // bleu
    Color32::from_rgb(0xF2, 0xC1, 0x4E), // ambre
    Color32::from_rgb(0x7B, 0xD8, 0x8F), // vert
    Color32::from_rgb(0xC7, 0x92, 0xEA), // violet
    Color32::from_rgb(0x4F, 0xD1, 0xC5), // turquoise
    Color32::from_rgb(0xC3, 0xE8, 0x8D), // citron vert
    Color32::from_rgb(0x89, 0xDD, 0xFF), // ciel
    Color32::from_rgb(0xA6, 0xAC, 0xEC), // lavande
    Color32::from_rgb(0xE6, 0xC7, 0x9C), // sable
    Color32::from_rgb(0x9E, 0xE6, 0xCF), // menthe
];

const MIN_WPM: u32 = 60;

/// Touche de commande affichée dans l'aide (Cmd sur Mac, Ctrl ailleurs).
#[cfg(target_os = "macos")]
const CMD: &str = "Cmd";
#[cfg(not(target_os = "macos"))]
const CMD: &str = "Ctrl";
const MAX_WPM: u32 = 1500;

// ---------------------------------------------------------------------------
// État sauvegardé

/// Police de lecture (toutes sous licence SIL Open Font License, intégrées au programme).
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Default, Debug)]
enum ReadingFont {
    #[default]
    Atkinson,
    Lexend,
    Andika,
    OpenDyslexic,
}

impl ReadingFont {
    const ALL: [ReadingFont; 4] = [
        ReadingFont::Atkinson,
        ReadingFont::Lexend,
        ReadingFont::Andika,
        ReadingFont::OpenDyslexic,
    ];

    fn key(self) -> &'static str {
        match self {
            ReadingFont::Atkinson => "atkinson",
            ReadingFont::Lexend => "lexend",
            ReadingFont::Andika => "andika",
            ReadingFont::OpenDyslexic => "opendyslexic",
        }
    }

    fn label(self) -> &'static str {
        match self {
            ReadingFont::Atkinson => "Atkinson Hyperlegible",
            ReadingFont::Lexend => "Lexend",
            ReadingFont::Andika => "Andika",
            ReadingFont::OpenDyslexic => "OpenDyslexic",
        }
    }

    fn hint(self) -> &'static str {
        match self {
            ReadingFont::Atkinson => "Lettres très distinctes (l, I, 1, 0, O) ; conçue pour les malvoyants.",
            ReadingFont::Lexend => "Espacement large, pensée pour la fluidité de lecture.",
            ReadingFont::Andika => "Formes simples et claires, pensée pour les lecteurs débutants.",
            ReadingFont::OpenDyslexic => "Bas des lettres alourdi pour limiter les inversions : pour les dyslexiques.",
        }
    }

    fn family(self, bold: bool) -> FontFamily {
        let suffix = if bold { "-bold" } else { "" };
        FontFamily::Name(format!("read-{}{suffix}", self.key()).into())
    }

    /// Resserrement des lettres (en fraction de la taille) : OpenDyslexic a des chasses très larges.
    fn letter_spacing(self) -> f32 {
        match self {
            ReadingFont::OpenDyslexic => -0.15,
            _ => 0.0,
        }
    }

    fn next(self) -> ReadingFont {
        let i = Self::ALL.iter().position(|f| *f == self).unwrap_or(0);
        Self::ALL[(i + 1) % Self::ALL.len()]
    }
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
struct Settings {
    font: ReadingFont,
    wpm: u32,
    font_size: f32,
    color_speakers: bool,
    show_speaker_name: bool,
    show_context: bool,
    smart_pauses: bool,
    /// Raccourci global « lire la sélection » (voir `shortcut.rs`)
    global_shortcut: String,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            global_shortcut: shortcut::DEFAULT.to_owned(),
            wpm: 300,
            font_size: 64.0,
            color_speakers: true,
            show_speaker_name: true,
            show_context: true,
            smart_pauses: true,
            font: ReadingFont::default(),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Default)]
struct Progress {
    pos: usize,
    total: usize,
}

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct Persist {
    settings: Settings,
    progress: HashMap<String, Progress>,
    recent: Vec<String>,
}

// ---------------------------------------------------------------------------

enum Action {
    TogglePlay,
    Back(usize),
    Forward(usize),
    PrevSentence,
    NextSentence,
    PrevParagraph,
    NextParagraph,
    ChapterStart,
    NextChapter,
    Speed(i32),
    FontSize(f32),
    Open,
    Fullscreen,
    Escape,
    ToggleChapters,
    ToggleHelp,
    NextFont,
}

pub struct FastReadApp {
    persist: Persist,
    book: Option<Book>,
    book_key: String,
    loading: Option<(PathBuf, Receiver<Result<Book, String>>)>,
    error: Option<String>,
    pos: usize,
    playing: bool,
    next_at: f64,
    toast: Option<(String, f64)>,
    show_chapters: bool,
    show_settings: bool,
    show_help: bool,
    speaker_colors: Vec<Color32>,
    local_files: Vec<PathBuf>,
    scrolled_to: Option<usize>,
    shortcut: Option<GlobalShortcut>,
    shortcut_error: Option<String>,
    /// les réglages attendent la nouvelle combinaison du raccourci global
    recording_shortcut: bool,
}

impl FastReadApp {
    pub fn new(cc: &eframe::CreationContext<'_>, initial: Option<PathBuf>) -> Self {
        setup_fonts(&cc.egui_ctx);
        setup_style(&cc.egui_ctx);

        let persist: Persist = cc
            .storage
            .and_then(|s| eframe::get_value(s, eframe::APP_KEY))
            .unwrap_or_default();

        let mut app = FastReadApp {
            persist,
            book: None,
            book_key: String::new(),
            loading: None,
            error: None,
            pos: 0,
            playing: false,
            next_at: 0.0,
            toast: None,
            show_chapters: false,
            show_settings: false,
            show_help: false,
            speaker_colors: Vec::new(),
            local_files: find_local_books(),
            scrolled_to: None,
            shortcut: None,
            shortcut_error: None,
            recording_shortcut: false,
        };

        // fenêtre native, pour que le raccourci global puisse la ramener au premier plan
        #[cfg(windows)]
        let window = {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            cc.window_handle().ok().and_then(|h| match h.as_raw() {
                RawWindowHandle::Win32(w) => Some(w.hwnd.get()),
                _ => None,
            })
        };
        #[cfg(target_os = "linux")]
        let window = {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            cc.window_handle().ok().and_then(|h| match h.as_raw() {
                RawWindowHandle::Xlib(w) => Some(w.window as isize),
                RawWindowHandle::Xcb(w) => Some(w.window.get() as isize),
                _ => None,
            })
        };
        #[cfg(not(any(windows, target_os = "linux")))]
        let window = None;
        match GlobalShortcut::new(&cc.egui_ctx, window) {
            Ok(mut s) => {
                app.shortcut_error = s.set(&app.persist.settings.global_shortcut).err();
                app.shortcut = Some(s);
            }
            Err(e) => app.shortcut_error = Some(e),
        }

        let start = initial.or_else(|| {
            app.persist
                .recent
                .first()
                .map(PathBuf::from)
                .filter(|p| p.exists())
        });
        if let Some(path) = start {
            app.open(path, &cc.egui_ctx);
        }
        app
    }

    // --- chargement --------------------------------------------------------

    fn open(&mut self, path: PathBuf, ctx: &egui::Context) {
        self.remember_position();
        self.playing = false;
        let path = std::path::absolute(&path).unwrap_or(path);
        let (tx, rx) = channel();
        let ctx2 = ctx.clone();
        let p2 = path.clone();
        std::thread::spawn(move || {
            let result = source::load(&p2).map(Book::build);
            let _ = tx.send(result);
            ctx2.request_repaint();
        });
        self.loading = Some((path, rx));
        self.error = None;
    }

    fn open_dialog(&mut self, ctx: &egui::Context) {
        let mut dialog = rfd::FileDialog::new()
            .set_title("Ouvrir un livre")
            .add_filter("Livres (PDF, TXT)", &["pdf", "txt"]);
        // dossier du dernier livre, sinon le dossier courant (sauf "/" : app lancée depuis le Finder)
        let last_dir = self
            .persist
            .recent
            .first()
            .and_then(|r| Path::new(r).parent().map(Path::to_path_buf))
            .filter(|d| d.is_dir());
        let cwd = std::env::current_dir().ok().filter(|d| d.parent().is_some());
        if let Some(dir) = last_dir.or(cwd) {
            dialog = dialog.set_directory(dir);
        }
        if let Some(path) = dialog.pick_file() {
            self.open(path, ctx);
        }
    }

    fn poll_loading(&mut self, ctx: &egui::Context) {
        let Some((path, rx)) = &self.loading else { return };
        match rx.try_recv() {
            Ok(Ok(book)) => {
                let key = path.to_string_lossy().into_owned();
                self.loading = None;
                self.install(book, Some(key), ctx);
            }
            Ok(Err(e)) => {
                self.error = Some(e);
                self.loading = None;
            }
            Err(TryRecvError::Disconnected) => {
                self.error = Some("Le chargement a échoué de façon inattendue.".to_owned());
                self.loading = None;
            }
            Err(TryRecvError::Empty) => {}
        }
    }

    /// Texte reçu du raccourci global : on le lit tout de suite.
    fn poll_shortcut(&mut self, ctx: &egui::Context) {
        let Some(captured) = self.shortcut.as_ref().and_then(GlobalShortcut::try_recv) else {
            return;
        };
        let now = ctx.input(|i| i.time);
        let (text, title) = match captured {
            Captured::Selection(t) => (t, "Texte sélectionné"),
            Captured::Clipboard(t) => (t, "Presse-papiers"),
            Captured::Nothing => {
                self.toast = Some(("Aucun texte sélectionné ni copié".to_owned(), now + 2.5));
                return;
            }
        };
        let paragraphs = source::paragraphs_from_text(&text);
        if paragraphs.is_empty() {
            self.toast = Some(("Aucun texte à lire".to_owned(), now + 2.5));
            return;
        }
        self.remember_position();
        self.loading = None;
        self.error = None;
        let book = Book::build(source::Document {
            title: title.to_owned(),
            paragraphs,
        });
        self.install(book, None, ctx);
        self.show_chapters = false;
        self.show_settings = false;
        self.show_help = false;
        self.set_playing(true, now);
        self.next_at += 0.4; // le temps que la fenêtre passe au premier plan
    }

    /// `key` : chemin du livre, pour mémoriser la position ; `None` pour un
    /// texte venu du raccourci global (ni position ni « récents »).
    fn install(&mut self, book: Book, key: Option<String>, ctx: &egui::Context) {
        // Couleurs : les personnages qui parlent le plus reçoivent les couleurs les plus distinctes.
        let mut order: Vec<usize> = (0..book.speakers.len())
            .filter(|&i| !book.speakers[i].generic)
            .collect();
        order.sort_by_key(|&i| std::cmp::Reverse(book.speakers[i].lines));
        let mut colors = vec![SPEECH_UNKNOWN; book.speakers.len()];
        for (rank, &i) in order.iter().enumerate() {
            colors[i] = PALETTE[rank % PALETTE.len()];
        }
        colors[VOICE_A as usize] = VOICE_A_COLOR;
        colors[VOICE_B as usize] = VOICE_B_COLOR;
        colors[NARRATOR as usize] = NARRATOR_COLOR;
        self.speaker_colors = colors;

        let key = key.unwrap_or_default();
        let saved = self.persist.progress.get(&key).copied().unwrap_or_default();
        self.pos = saved.pos.min(book.words.len().saturating_sub(1));
        if !key.is_empty() {
            self.persist.recent.retain(|r| r != &key);
            self.persist.recent.insert(0, key.clone());
            self.persist.recent.truncate(8);
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Title(format!(
            "{} — FastRead",
            book.title
        )));
        self.book_key = key;
        self.book = Some(book);
        self.scrolled_to = None;
        self.remember_position();
    }

    fn remember_position(&mut self) {
        if self.book_key.is_empty() {
            return; // texte ponctuel (raccourci global) : rien à mémoriser
        }
        if let Some(book) = &self.book {
            self.persist.progress.insert(
                self.book_key.clone(),
                Progress {
                    pos: self.pos,
                    total: book.words.len(),
                },
            );
        }
    }

    // --- lecture -----------------------------------------------------------

    fn word_duration(&self, i: usize) -> f64 {
        let s = &self.persist.settings;
        let base = 60.0 / s.wpm.max(1) as f64;
        match &self.book {
            Some(b) if s.smart_pauses => base * b.words.get(i).map_or(1.0, |w| w.delay as f64),
            _ => base,
        }
    }

    fn set_playing(&mut self, playing: bool, now: f64) {
        let Some(book) = &self.book else { return };
        if playing && self.pos + 1 >= book.words.len() {
            self.pos = 0;
        }
        self.playing = playing;
        if playing {
            // petit temps d'amorce pour que l'œil se pose
            self.next_at = now + self.word_duration(self.pos) + 0.25;
        } else {
            self.remember_position();
        }
    }

    fn seek(&mut self, pos: usize, now: f64) {
        let Some(book) = &self.book else { return };
        self.pos = pos.min(book.words.len().saturating_sub(1));
        if self.playing {
            self.next_at = now + self.word_duration(self.pos);
        }
    }

    fn tick(&mut self, ctx: &egui::Context) {
        if !self.playing {
            return;
        }
        let Some(len) = self.book.as_ref().map(|b| b.words.len()) else { return };
        let now = ctx.input(|i| i.time);
        let mut steps = 0;
        while now >= self.next_at && self.playing {
            if self.pos + 1 >= len {
                self.set_playing(false, now);
                break;
            }
            self.pos += 1;
            let d = self.word_duration(self.pos);
            self.next_at += d;
            if now - self.next_at > 0.25 {
                // l'application a pris du retard (fenêtre déplacée…) : on ne rattrape pas
                self.next_at = now + d;
            }
            steps += 1;
            if steps > 20 {
                break;
            }
        }
        if self.playing {
            ctx.request_repaint_after(Duration::from_secs_f64((self.next_at - now).max(0.001)));
        }
    }

    fn apply(&mut self, action: Action, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        match action {
            Action::Open => return self.open_dialog(ctx),
            Action::Fullscreen => {
                let fs = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
                ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(!fs));
                return;
            }
            Action::Escape => {
                if self.show_help || self.show_chapters || self.show_settings {
                    self.show_help = false;
                    self.show_chapters = false;
                    self.show_settings = false;
                } else if ctx.input(|i| i.viewport().fullscreen.unwrap_or(false)) {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
                } else if self.playing {
                    self.set_playing(false, now);
                }
                return;
            }
            Action::NextFont => {
                let s = &mut self.persist.settings;
                s.font = s.font.next();
                self.toast = Some((s.font.label().to_owned(), now + 1.4));
                return;
            }
            Action::ToggleHelp => {
                self.show_help = !self.show_help;
                return;
            }
            Action::Speed(delta) => {
                let s = &mut self.persist.settings;
                s.wpm = (s.wpm as i32 + delta).clamp(MIN_WPM as i32, MAX_WPM as i32) as u32;
                self.toast = Some((format!("{} mots/min", s.wpm), now + 1.2));
                return;
            }
            Action::FontSize(delta) => {
                let s = &mut self.persist.settings;
                s.font_size = (s.font_size + delta).clamp(24.0, 160.0);
                self.toast = Some((format!("Taille {:.0}", s.font_size), now + 1.0));
                return;
            }
            _ => {}
        }

        let Some(book) = &self.book else { return };
        let len = book.words.len();
        let pos = self.pos;
        let para = book.paragraph_of(pos);
        let target = match action {
            Action::TogglePlay => {
                let p = !self.playing;
                self.set_playing(p, now);
                return;
            }
            Action::ToggleChapters => {
                self.show_chapters = !self.show_chapters;
                return;
            }
            Action::Back(n) => {
                self.set_playing(false, now);
                pos.saturating_sub(n)
            }
            Action::Forward(n) => {
                self.set_playing(false, now);
                (pos + n).min(len - 1)
            }
            Action::PrevSentence => book.sentence_start_before(pos),
            Action::NextSentence => book.next_sentence_start(pos),
            Action::PrevParagraph => {
                let start = book.paragraphs[para].start;
                if pos > start {
                    start
                } else {
                    book.paragraphs[para.saturating_sub(1)].start
                }
            }
            Action::NextParagraph => book
                .paragraphs
                .get(para + 1)
                .map_or(len - 1, |p| p.start),
            Action::ChapterStart => match book.chapter_of(pos) {
                Some(c) if book.chapters[c].start < pos => book.chapters[c].start,
                Some(c) if c > 0 => book.chapters[c - 1].start,
                _ => 0,
            },
            Action::NextChapter => {
                let next = book.chapter_of(pos).map_or(0, |c| c + 1);
                book.chapters.get(next).map_or(len - 1, |c| c.start)
            }
            _ => return,
        };
        self.seek(target, now);
        self.remember_position();
    }

    fn handle_input(&mut self, ctx: &egui::Context) {
        // fichiers glissés-déposés
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .collect()
        });
        if let Some(path) = dropped.into_iter().next() {
            self.open(path, ctx);
        }

        // enregistrement d'un nouveau raccourci global : on capte la prochaine combinaison
        if self.recording_shortcut {
            let mut result: Option<Option<Result<String, String>>> = None;
            ctx.input_mut(|i| {
                i.events.retain(|e| match e {
                    egui::Event::Key {
                        key,
                        physical_key,
                        pressed: true,
                        modifiers,
                        ..
                    } => {
                        // on attend la touche principale : Ctrl, Alt… seuls ne comptent pas
                        let modifier_only = matches!(
                            key,
                            Key::ShiftLeft
                                | Key::ShiftRight
                                | Key::ControlLeft
                                | Key::ControlRight
                                | Key::AltLeft
                                | Key::AltRight
                                | Key::SuperLeft
                                | Key::SuperRight
                        );
                        if result.is_none() && !modifier_only {
                            // Mac : position physique de la touche (ce qu'attend le système)
                            let k = if cfg!(target_os = "macos") {
                                physical_key.unwrap_or(*key)
                            } else {
                                *key
                            };
                            result = Some(if *key == Key::Escape && modifiers.is_none() {
                                None
                            } else {
                                Some(shortcut::from_egui(k, *modifiers))
                            });
                        }
                        false
                    }
                    egui::Event::Key { .. }
                    | egui::Event::Text(_)
                    | egui::Event::Copy
                    | egui::Event::Cut
                    | egui::Event::Paste(_) => false,
                    _ => true,
                });
            });
            if let Some(r) = result {
                self.finish_recording(r, ctx);
            }
            return;
        }

        let mut actions = Vec::new();
        ctx.input_mut(|i| {
            let shift = i.modifiers.shift;
            let mut take = |m: Modifiers, k: Key| i.count_and_consume_key(m, k);
            if take(Modifiers::COMMAND, Key::O) > 0 {
                actions.push(Action::Open);
            }
            for _ in 0..take(Modifiers::COMMAND, Key::ArrowLeft) {
                actions.push(Action::PrevSentence);
            }
            for _ in 0..take(Modifiers::COMMAND, Key::ArrowRight) {
                actions.push(Action::NextSentence);
            }
            let step = if shift { 10 } else { 1 };
            for _ in 0..take(Modifiers::NONE, Key::ArrowLeft) {
                actions.push(Action::Back(step));
            }
            for _ in 0..take(Modifiers::NONE, Key::ArrowRight) {
                actions.push(Action::Forward(step));
            }
            let speed = if shift { 100 } else { 25 };
            for _ in 0..take(Modifiers::NONE, Key::ArrowUp) {
                actions.push(Action::Speed(speed));
            }
            for _ in 0..take(Modifiers::NONE, Key::ArrowDown) {
                actions.push(Action::Speed(-speed));
            }
            if take(Modifiers::NONE, Key::Space) > 0 {
                actions.push(Action::TogglePlay);
            }
            for _ in 0..take(Modifiers::NONE, Key::Backspace) {
                actions.push(Action::PrevSentence);
            }
            for _ in 0..take(Modifiers::NONE, Key::PageUp) {
                actions.push(Action::PrevParagraph);
            }
            for _ in 0..take(Modifiers::NONE, Key::PageDown) {
                actions.push(Action::NextParagraph);
            }
            if take(Modifiers::NONE, Key::Home) > 0 {
                actions.push(Action::ChapterStart);
            }
            if take(Modifiers::NONE, Key::End) > 0 {
                actions.push(Action::NextChapter);
            }
            for _ in 0..take(Modifiers::NONE, Key::Plus) + take(Modifiers::NONE, Key::Equals) {
                actions.push(Action::FontSize(4.0));
            }
            for _ in 0..take(Modifiers::NONE, Key::Minus) {
                actions.push(Action::FontSize(-4.0));
            }
            if take(Modifiers::NONE, Key::F11) > 0 || take(Modifiers::NONE, Key::F) > 0 {
                actions.push(Action::Fullscreen);
            }
            if take(Modifiers::NONE, Key::Escape) > 0 {
                actions.push(Action::Escape);
            }
            if take(Modifiers::NONE, Key::C) > 0 {
                actions.push(Action::ToggleChapters);
            }
            if take(Modifiers::NONE, Key::P) > 0 {
                actions.push(Action::NextFont);
            }
            if take(Modifiers::NONE, Key::F1) > 0 || take(Modifiers::NONE, Key::H) > 0 {
                actions.push(Action::ToggleHelp);
            }
        });
        for a in actions {
            self.apply(a, ctx);
        }
    }

    fn start_recording(&mut self) {
        self.recording_shortcut = true;
        self.shortcut_error = None;
        if let Some(s) = &mut self.shortcut {
            s.suspend(); // sinon la combinaison actuelle n'arriverait pas jusqu'à nous
        }
    }

    /// `None` : annulé (Échap) ; `Some(Err)` : combinaison refusée, on attend la suivante.
    fn finish_recording(&mut self, result: Option<Result<String, String>>, ctx: &egui::Context) {
        let old = self.persist.settings.global_shortcut.clone();
        let Some(shortcut) = &mut self.shortcut else {
            self.recording_shortcut = false;
            return;
        };
        match result {
            None => {
                self.recording_shortcut = false;
                self.shortcut_error = shortcut.set(&old).err();
            }
            Some(Err(msg)) => self.shortcut_error = Some(msg),
            Some(Ok(spec)) => {
                self.recording_shortcut = false;
                match shortcut.set(&spec) {
                    Ok(()) => {
                        let now = ctx.input(|i| i.time);
                        self.toast = Some((format!("Raccourci : {}", shortcut::display(&spec)), now + 1.6));
                        self.persist.settings.global_shortcut = spec;
                        self.shortcut_error = None;
                    }
                    Err(e) => {
                        let _ = shortcut.set(&old);
                        self.shortcut_error = Some(e);
                    }
                }
            }
        }
    }

    fn voice_color(&self, voice: Voice) -> Color32 {
        match voice {
            Voice::Narration => TEXT,
            Voice::Heading => HEADING,
            Voice::Speech(_) if !self.persist.settings.color_speakers => TEXT,
            Voice::Speech(None) => SPEECH_UNKNOWN,
            Voice::Speech(Some(id)) => self
                .speaker_colors
                .get(id as usize)
                .copied()
                .unwrap_or(SPEECH_UNKNOWN),
        }
    }

    // --- interface ---------------------------------------------------------

    fn top_bar(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.label(RichText::new("Fast").size(19.0).color(TEXT));
            ui.label(RichText::new("R").size(19.0).color(RED));
            ui.label(RichText::new("ead").size(19.0).color(TEXT));
            ui.spacing_mut().item_spacing.x = 8.0;
            if let Some(book) = &self.book {
                ui.add_space(14.0);
                ui.label(RichText::new(&book.title).color(DIM));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("Aide").on_hover_text("Raccourcis clavier (H)").clicked() {
                    self.show_help = !self.show_help;
                }
                if ui.button("Réglages").clicked() {
                    self.show_settings = !self.show_settings;
                }
                if self.book.is_some()
                    && ui
                        .button("Chapitres")
                        .on_hover_text("Table des chapitres (C)")
                        .clicked()
                {
                    self.show_chapters = !self.show_chapters;
                }
                if ui.button("Ouvrir…").on_hover_text(format!("{CMD}+O")).clicked() {
                    self.open_dialog(&ctx);
                }
            });
        });
    }

    fn bottom_bar(&mut self, ui: &mut egui::Ui) {
        let Some(book) = &self.book else { return };
        let now = ui.input(|i| i.time);
        let len = book.words.len().max(1);

        // barre de progression cliquable
        let (rect, resp) =
            ui.allocate_exact_size(vec2(ui.available_width(), 18.0), Sense::click_and_drag());
        let painter = ui.painter_at(rect.expand(4.0));
        let track = Rect::from_center_size(rect.center(), vec2(rect.width(), 4.0));
        painter.rect_filled(track, CornerRadius::same(2), FAINT);
        let frac = self.pos as f32 / (len - 1).max(1) as f32;
        let mut filled = track;
        filled.max.x = track.min.x + track.width() * frac;
        painter.rect_filled(filled, CornerRadius::same(2), ACCENT);
        for ch in &book.chapters {
            let x = track.min.x + track.width() * ch.start as f32 / len as f32;
            painter.line_segment(
                [pos2(x, track.min.y - 3.0), pos2(x, track.max.y + 3.0)],
                Stroke::new(1.0, GUIDE),
            );
        }
        let hx = track.min.x + track.width() * frac;
        painter.circle_filled(pos2(hx, track.center().y), if resp.hovered() || resp.dragged() { 7.0 } else { 5.0 }, ACCENT);

        let mut seek_to = None;
        if let Some(p) = resp.hover_pos() {
            let f = ((p.x - track.min.x) / track.width()).clamp(0.0, 1.0);
            let w = ((len - 1) as f32 * f).round() as usize;
            let label = book
                .chapter_of(w)
                .map(|c| book.chapters[c].title.clone())
                .unwrap_or_else(|| "Début".to_owned());
            resp.clone()
                .on_hover_text_at_pointer(format!("{label} — {:.0} %", f * 100.0));
        }
        if (resp.clicked() || resp.dragged())
            && let Some(p) = resp.interact_pointer_pos() {
                let f = ((p.x - track.min.x) / track.width()).clamp(0.0, 1.0);
                seek_to = Some(((len - 1) as f32 * f).round() as usize);
            }

        // ligne d'état
        let wpm = self.persist.settings.wpm as f64;
        let secs_left = |from: usize, to: usize| -> f64 {
            let units = if self.persist.settings.smart_pauses {
                (book.delay_prefix[to] - book.delay_prefix[from]) as f64
            } else {
                (to - from) as f64
            };
            units * 60.0 / wpm
        };
        let chapter = book.chapter_of(self.pos);
        let chapter_end = chapter
            .and_then(|c| book.chapters.get(c + 1))
            .map_or(book.words.len(), |c| c.start);
        let left_book = secs_left(self.pos, book.words.len());
        let left_chapter = secs_left(self.pos, chapter_end.max(self.pos));
        let title = chapter.map(|c| book.chapters[c].title.clone()).unwrap_or_default();

        ui.horizontal(|ui| {
            // icône lecture / pause dessinée (les glyphes emoji s'affichent mal)
            let (r, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
            let p = ui.painter();
            if self.playing {
                p.add(egui::Shape::convex_polygon(
                    vec![
                        pos2(r.left() + 2.0, r.top() + 1.0),
                        pos2(r.right() - 1.0, r.center().y),
                        pos2(r.left() + 2.0, r.bottom() - 1.0),
                    ],
                    ACCENT,
                    Stroke::NONE,
                ));
            } else {
                for x in [r.left() + 2.5, r.left() + 8.5] {
                    p.rect_filled(
                        Rect::from_min_size(pos2(x, r.top() + 1.0), vec2(3.5, 12.0)),
                        CornerRadius::same(1),
                        DIM,
                    );
                }
            }
            ui.label(RichText::new(title).color(DIM));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(
                    RichText::new(format!(
                        "{:.0} %   ·   {} mots/min   ·   fin du chapitre {}   ·   fin du livre {}",
                        frac * 100.0,
                        self.persist.settings.wpm,
                        fmt_duration(left_chapter),
                        fmt_duration(left_book)
                    ))
                    .color(DIM),
                );
            });
        });

        if let Some(t) = seek_to {
            self.seek(t, now);
            self.remember_position();
            self.scrolled_to = None;
        }
    }

    fn reader(&mut self, ui: &mut egui::Ui) {
        let rect = ui.max_rect();
        let bg = ui.allocate_rect(rect, Sense::click());
        if bg.clicked() {
            let now = ui.input(|i| i.time);
            let p = !self.playing;
            self.set_playing(p, now);
        }
        let Some(book) = &self.book else { return };
        if book.words.is_empty() {
            return;
        }
        let w = &book.words[self.pos];
        let s = self.persist.settings.clone();
        let show_context = s.show_context && !self.playing;

        let cx = rect.center().x;
        let cy = if show_context {
            rect.top() + (rect.height() * 0.28).max(110.0)
        } else {
            rect.center().y - rect.height() * 0.05
        };
        let painter = ui.painter_at(rect);
        let fs = s.font_size;

        // repères (lignes + encoches au-dessus et au-dessous de la lettre rouge)
        let half = (fs * 5.5).clamp(180.0, rect.width() * 0.45);
        let gap = fs * 0.9;
        let (top_y, bot_y) = (cy - gap, cy + gap);
        let guide = Stroke::new(1.0, FAINT);
        painter.line_segment([pos2(cx - half, top_y), pos2(cx + half, top_y)], guide);
        painter.line_segment([pos2(cx - half, bot_y), pos2(cx + half, bot_y)], guide);
        let notch = Stroke::new(2.0, GUIDE);
        painter.line_segment([pos2(cx, top_y), pos2(cx, top_y + fs * 0.22)], notch);
        painter.line_segment([pos2(cx, bot_y), pos2(cx, bot_y - fs * 0.22)], notch);

        // le mot
        let color = self.voice_color(w.voice);
        let family = s.font.family(w.voice == Voice::Heading);
        draw_word(
            &painter,
            &w.text,
            w.orp,
            pos2(cx, cy),
            fs,
            (family, s.font.letter_spacing()),
            color,
            RED,
            rect.width() * 0.47,
        );

        // nom du personnage qui parle
        if s.show_speaker_name {
            let label = match w.voice {
                Voice::Speech(Some(id)) => Some(book.speakers[id as usize].name.clone()),
                Voice::Speech(None) => Some("…".to_owned()),
                _ => None,
            };
            if let Some(label) = label {
                painter.text(
                    pos2(cx, top_y - 10.0),
                    Align2::CENTER_BOTTOM,
                    label,
                    FontId::new((fs * 0.32).max(16.0), s.font.family(false)),
                    if s.color_speakers { color } else { DIM },
                );
            }
        }

        // indication pause
        if !self.playing {
            painter.text(
                pos2(cx, bot_y + 14.0),
                Align2::CENTER_TOP,
                "En pause — Espace pour lire",
                FontId::proportional(14.0),
                DIM,
            );
        }

        // message temporaire (vitesse, taille)
        let now = ui.input(|i| i.time);
        if let Some((msg, until)) = &self.toast {
            if now < *until {
                let alpha = ((until - now) / 0.4).min(1.0) as f32;
                painter.text(
                    pos2(cx, rect.top() + 26.0),
                    Align2::CENTER_CENTER,
                    msg,
                    FontId::proportional(20.0),
                    TEXT.gamma_multiply(alpha),
                );
                ui.ctx().request_repaint();
            } else {
                self.toast = None;
            }
        }

        if show_context {
            let width = rect.width().min(820.0) - 32.0;
            let ctx_rect = Rect::from_min_max(
                pos2(cx - width / 2.0, bot_y + 52.0),
                pos2(cx + width / 2.0, rect.bottom() - 12.0),
            );
            if ctx_rect.height() > 60.0 {
                let mut child = ui.new_child(UiBuilder::new().max_rect(ctx_rect));
                if let Some(target) = self.context_view(&mut child) {
                    self.pos = target;
                    self.remember_position();
                }
            }
        }
    }

    /// Paragraphe courant (et voisins) ; un clic sur un mot s'y positionne.
    fn context_view(&mut self, ui: &mut egui::Ui) -> Option<usize> {
        let book = self.book.as_ref()?;
        let p = book.paragraph_of(self.pos);
        let first = p.saturating_sub(1);
        let last = (p + 1).min(book.paragraphs.len() - 1);
        let mut clicked = None;
        let need_scroll = self.scrolled_to != Some(self.pos);

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for pi in first..=last {
                    let para = &book.paragraphs[pi];
                    let current_para = pi == p;
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(5.0, 5.0);
                        for wi in para.start..para.end {
                            let w = &book.words[wi];
                            let base = self.voice_color(w.voice);
                            let heading = w.voice == Voice::Heading;
                            let mut text = RichText::new(&w.text)
                                .size(19.0)
                                .family(self.persist.settings.font.family(heading))
                                .extra_letter_spacing(self.persist.settings.font.letter_spacing() * 19.0);
                            text = if wi == self.pos {
                                text.color(Color32::WHITE).background_color(HIGHLIGHT_BG)
                            } else if current_para {
                                text.color(base.gamma_multiply(0.85))
                            } else {
                                text.color(base.gamma_multiply(0.4))
                            };
                            let mut r = ui.add(
                                egui::Label::new(text)
                                    .sense(Sense::click())
                                    .selectable(false),
                            );
                            if let Voice::Speech(Some(id)) = w.voice {
                                r = r.on_hover_text(&book.speakers[id as usize].name);
                            }
                            if r.clicked() {
                                clicked = Some(wi);
                            }
                            if wi == self.pos && need_scroll {
                                r.scroll_to_me(Some(Align::Center));
                            }
                        }
                    });
                    ui.add_space(12.0);
                }
            });
        if need_scroll {
            self.scrolled_to = Some(self.pos);
        }
        clicked
    }

    fn welcome(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let mut to_open = None;
        ui.vertical_centered(|ui| {
            ui.add_space((ui.available_height() * 0.14).max(20.0));
            ui.horizontal(|ui| {
                let w = 290.0;
                ui.add_space((ui.available_width() - w).max(0.0) / 2.0);
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.label(RichText::new("Fast").size(64.0).color(TEXT));
                ui.label(RichText::new("R").size(64.0).color(RED));
                ui.label(RichText::new("ead").size(64.0).color(TEXT));
            });
            ui.label(RichText::new("Lecture rapide, un mot à la fois").size(18.0).color(DIM));
            ui.add_space(28.0);
            let open = egui::Button::new(RichText::new("Ouvrir un livre (PDF ou TXT)…").size(18.0))
                .min_size(vec2(300.0, 44.0))
                .corner_radius(8);
            if ui.add(open).clicked() {
                self.open_dialog(&ctx);
            }
            ui.add_space(6.0);
            ui.label(RichText::new("ou glissez-déposez un fichier dans la fenêtre").color(DIM));

            if let Some(err) = &self.error {
                ui.add_space(16.0);
                ui.label(RichText::new(err).color(RED));
            }

            let recent: Vec<String> = self
                .persist
                .recent
                .iter()
                .filter(|r| Path::new(r).exists())
                .cloned()
                .collect();
            let local: Vec<PathBuf> = self
                .local_files
                .iter()
                .filter(|p| {
                    let abs = std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf());
                    !recent.contains(&abs.to_string_lossy().into_owned())
                })
                .cloned()
                .collect();

            if !recent.is_empty() {
                ui.add_space(30.0);
                ui.label(RichText::new("Lectures récentes").color(DIM));
                ui.add_space(4.0);
                for r in &recent {
                    let name = Path::new(r)
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| r.clone());
                    let pct = self
                        .persist
                        .progress
                        .get(r)
                        .filter(|p| p.total > 0)
                        .map(|p| format!("   {:.0} %", p.pos as f32 * 100.0 / p.total as f32))
                        .unwrap_or_default();
                    if ui
                        .add(egui::Button::new(format!("{name}{pct}")).min_size(vec2(300.0, 30.0)))
                        .on_hover_text(r)
                        .clicked()
                    {
                        to_open = Some(PathBuf::from(r));
                    }
                }
            }
            if !local.is_empty() {
                ui.add_space(24.0);
                ui.label(RichText::new("Dans ce dossier").color(DIM));
                ui.add_space(4.0);
                for p in &local {
                    let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    if ui.add(egui::Button::new(name).min_size(vec2(300.0, 30.0))).clicked() {
                        to_open = Some(p.clone());
                    }
                }
            }
        });
        if let Some(p) = to_open {
            self.open(p, &ctx);
        }
    }

    fn windows(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);

        if self.show_chapters {
            let mut open = true;
            let mut jump = None;
            if let Some(book) = &self.book {
                let current = book.chapter_of(self.pos);
                egui::Window::new("Chapitres")
                    .open(&mut open)
                    .collapsible(false)
                    .default_width(340.0)
                    .default_height(420.0)
                    .anchor(Align2::RIGHT_TOP, vec2(-16.0, 56.0))
                    .show(ctx, |ui| {
                        if book.chapters.is_empty() {
                            ui.label(RichText::new("Aucun chapitre détecté dans ce livre.").color(DIM));
                        }
                        egui::ScrollArea::vertical().show(ui, |ui| {
                            for (i, ch) in book.chapters.iter().enumerate() {
                                let r = ui.selectable_label(Some(i) == current, &ch.title);
                                if r.clicked() {
                                    jump = Some(ch.start);
                                }
                            }
                        });
                    });
            }
            self.show_chapters = open;
            if let Some(j) = jump {
                self.set_playing(false, now);
                self.seek(j, now);
                self.remember_position();
            }
        }

        if self.show_settings {
            let mut open = true;
            let mut record = false;
            let recording = self.recording_shortcut;
            let shortcut_error = self.shortcut_error.clone();
            let shortcut_available = self.shortcut.is_some();
            egui::Window::new("Réglages")
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .default_width(380.0)
                .anchor(Align2::RIGHT_TOP, vec2(-16.0, 56.0))
                .show(ctx, |ui| {
                    let s = &mut self.persist.settings;
                    ui.spacing_mut().slider_width = 220.0;
                    egui::Grid::new("settings").num_columns(2).spacing([16.0, 10.0]).show(ui, |ui| {
                        ui.label("Vitesse");
                        ui.add(egui::Slider::new(&mut s.wpm, MIN_WPM..=MAX_WPM).suffix(" mots/min").step_by(5.0));
                        ui.end_row();
                        ui.label("Taille du mot");
                        ui.add(egui::Slider::new(&mut s.font_size, 24.0..=160.0).suffix(" px"));
                        ui.end_row();
                        ui.label("Police");
                        egui::ComboBox::from_id_salt("font")
                            .width(220.0)
                            .selected_text(RichText::new(s.font.label()).family(s.font.family(false)))
                            .show_ui(ui, |ui| {
                                for f in ReadingFont::ALL {
                                    ui.selectable_value(
                                        &mut s.font,
                                        f,
                                        RichText::new(f.label()).size(18.0).family(f.family(false)),
                                    )
                                    .on_hover_text(f.hint());
                                }
                            });
                        ui.end_row();
                    });
                    ui.label(RichText::new(s.font.hint()).small().color(DIM));
                    ui.add_space(6.0);
                    ui.checkbox(&mut s.smart_pauses, "Pauses naturelles (ponctuation, mots longs)");
                    ui.checkbox(&mut s.color_speakers, "Couleur différente pour chaque personnage");
                    ui.checkbox(&mut s.show_speaker_name, "Afficher le nom de celui qui parle");
                    ui.checkbox(&mut s.show_context, "Afficher le texte autour en pause");

                    ui.add_space(10.0);
                    ui.separator();
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Raccourci global").strong());
                        let (label, color) = if recording {
                            ("Tapez la combinaison… (Échap : annuler)".to_owned(), ACCENT)
                        } else {
                            (shortcut::display(&s.global_shortcut), TEXT)
                        };
                        let button = ui
                            .add_enabled(shortcut_available, egui::Button::new(RichText::new(label).color(color)))
                            .on_hover_text("Cliquez, puis tapez la nouvelle combinaison");
                        if button.clicked() && !recording {
                            record = true;
                        }
                    });
                    ui.label(
                        RichText::new(if cfg!(target_os = "macos") {
                            "Depuis n'importe quelle application : lit le texte sélectionné, \
                             sinon le presse-papiers. FastRead doit rester ouvert (même réduit). \
                             macOS demande d'autoriser FastRead dans Confidentialité › Accessibilité."
                        } else {
                            "Depuis n'importe quelle application : lit le texte sélectionné, \
                             sinon le presse-papiers. FastRead doit rester ouvert (même réduit)."
                        })
                        .small()
                        .color(DIM),
                    );
                    if let Some(err) = &shortcut_error {
                        ui.label(RichText::new(err).small().color(RED));
                    }

                    if let Some(book) = &self.book {
                        ui.add_space(10.0);
                        ui.separator();
                        ui.label(RichText::new("Personnages détectés").strong());
                        ui.label(
                            RichText::new("Détection automatique : quelques répliques peuvent être mal attribuées.")
                                .small()
                                .color(DIM),
                        );
                        ui.add_space(4.0);
                        let mut list: Vec<usize> = (0..book.speakers.len())
                            .filter(|&i| book.speakers[i].lines > 0)
                            .collect();
                        list.sort_by_key(|&i| std::cmp::Reverse(book.speakers[i].lines));
                        egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
                            for i in list {
                                let sp = &book.speakers[i];
                                let c = self.speaker_colors.get(i).copied().unwrap_or(SPEECH_UNKNOWN);
                                ui.horizontal(|ui| {
                                    let (r, _) = ui.allocate_exact_size(vec2(12.0, 12.0), Sense::hover());
                                    ui.painter().circle_filled(r.center(), 5.0, c);
                                    ui.label(RichText::new(&sp.name).color(c));
                                    ui.label(RichText::new(format!("{} répliques", sp.lines)).small().color(DIM));
                                });
                            }
                        });
                    }
                });
            self.show_settings = open;
            if record {
                self.start_recording();
            }
        }
        if !self.show_settings && self.recording_shortcut {
            self.finish_recording(None, ctx); // fenêtre fermée pendant l'enregistrement
        }

        if self.show_help {
            let mut open = true;
            egui::Window::new("Raccourcis clavier")
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                .show(ctx, |ui| {
                    let sentence_keys = format!("{CMD}+←  {CMD}+→");
                    let open_keys = format!("{CMD}+O");
                    let global_keys = shortcut::display(&self.persist.settings.global_shortcut);
                    let rows = [
                        (global_keys.as_str(), "Lire la sélection d'une autre application (partout)"),
                        ("Espace / clic", "Lecture / pause"),
                        ("↑  ↓", "Vitesse ±25 mots/min (Maj : ±100)"),
                        ("←  →", "Mot précédent / suivant (Maj : 10 mots)"),
                        (sentence_keys.as_str(), "Phrase précédente / suivante"),
                        ("Retour arrière", "Revenir au début de la phrase"),
                        ("Page↑  Page↓", "Paragraphe précédent / suivant"),
                        ("Début  Fin", "Début du chapitre / chapitre suivant"),
                        ("C", "Table des chapitres"),
                        ("P", "Changer de police"),
                        ("+  −", "Taille du texte"),
                        ("F  /  F11", "Plein écran"),
                        (open_keys.as_str(), "Ouvrir un livre"),
                        ("Échap", "Fermer / quitter le plein écran"),
                    ];
                    egui::Grid::new("help").num_columns(2).spacing([24.0, 8.0]).show(ui, |ui| {
                        for (k, v) in rows {
                            ui.label(RichText::new(k).color(ACCENT));
                            ui.label(v);
                            ui.end_row();
                        }
                    });
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new("En pause, cliquez sur un mot du texte affiché pour vous y placer.")
                            .color(DIM),
                    );
                });
            self.show_help = open;
        }
    }
}

impl eframe::App for FastReadApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.poll_loading(&ctx);
        self.poll_shortcut(&ctx);
        self.handle_input(&ctx);
        self.tick(&ctx);

        let bar = Frame::NONE.fill(BG).inner_margin(Margin::symmetric(16, 10));
        egui::Panel::top("top").frame(bar).show(ui, |ui| self.top_bar(ui));
        if self.book.is_some() && self.loading.is_none() {
            egui::Panel::bottom("bottom")
                .frame(bar)
                .show(ui, |ui| self.bottom_bar(ui));
        }
        egui::CentralPanel::no_frame()
            .frame(Frame::NONE.fill(BG))
            .show(ui, |ui| {
                if let Some((path, _)) = &self.loading {
                    let name = path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    ui.centered_and_justified(|ui| {
                        ui.vertical_centered(|ui| {
                            ui.add_space(ui.available_height() * 0.4);
                            ui.add(egui::Spinner::new().size(28.0));
                            ui.add_space(10.0);
                            ui.label(RichText::new(format!("Lecture de « {name} »…")).color(DIM));
                        });
                    });
                } else if self.book.is_some() {
                    self.reader(ui);
                } else {
                    self.welcome(ui);
                }
            });

        // aperçu du dépôt de fichier
        if ctx.input(|i| !i.raw.hovered_files.is_empty()) {
            let screen = ctx.content_rect();
            let painter = ctx.layer_painter(egui::LayerId::new(
                egui::Order::Foreground,
                egui::Id::unique("drop"),
            ));
            painter.rect_filled(screen, CornerRadius::ZERO, Color32::from_black_alpha(190));
            painter.text(
                screen.center(),
                Align2::CENTER_CENTER,
                "Déposez le livre pour l'ouvrir",
                FontId::proportional(26.0),
                TEXT,
            );
        }

        self.windows(&ctx);
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        self.remember_position();
        eframe::set_value(storage, eframe::APP_KEY, &self.persist);
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        BG.to_normalized_gamma_f32()
    }
}

// ---------------------------------------------------------------------------

/// Dessine le mot de sorte que la lettre de fixation soit exactement au centre.
#[allow(clippy::too_many_arguments)]
fn draw_word(
    painter: &egui::Painter,
    text: &str,
    orp: usize,
    center: Pos2,
    size: f32,
    (family, spacing_em): (FontFamily, f32),
    color: Color32,
    orp_color: Color32,
    max_half_width: f32,
) {
    let chars: Vec<char> = text.chars().collect();
    if chars.is_empty() {
        return;
    }
    let orp = orp.min(chars.len() - 1);
    let pre: String = chars[..orp].iter().collect();
    let mid: String = chars[orp..=orp].iter().collect();
    let post: String = chars[orp + 1..].iter().collect();

    let layout = |size: f32| {
        let part = |text: &String, color: Color32| {
            let format = egui::TextFormat {
                font_id: FontId::new(size, family.clone()),
                color,
                extra_letter_spacing: spacing_em * size,
                ..Default::default()
            };
            painter.layout_job(egui::text::LayoutJob::single_section(text.clone(), format))
        };
        (part(&pre, color), part(&mid, orp_color), part(&post, color))
    };
    let (mut g_pre, mut g_mid, mut g_post) = layout(size);
    let needed = (g_pre.size().x.max(g_post.size().x)) + g_mid.size().x / 2.0;
    let mut used_size = size;
    if needed > max_half_width {
        // mot très long : on réduit la taille pour qu'il tienne à l'écran
        used_size = size * max_half_width / needed;
        (g_pre, g_mid, g_post) = layout(used_size);
    }
    // l'espacement s'applique entre les lettres, donc aussi entre les trois morceaux
    let gap = spacing_em * used_size;
    let y = center.y - g_mid.size().y / 2.0;
    let mx = center.x - g_mid.size().x / 2.0;
    let mid_w = g_mid.size().x;
    let pre_w = g_pre.size().x;
    if !pre.is_empty() {
        painter.galley(pos2(mx - pre_w - gap, y), g_pre, color);
    }
    painter.galley(pos2(mx, y), g_mid, orp_color);
    if !post.is_empty() {
        painter.galley(pos2(mx + mid_w + gap, y), g_post, color);
    }
}

fn fmt_duration(secs: f64) -> String {
    let m = (secs / 60.0).round() as u64;
    if m < 1 {
        "dans < 1 min".to_owned()
    } else if m < 60 {
        format!("dans {m} min")
    } else {
        format!("dans {} h {:02}", m / 60, m % 60)
    }
}

fn find_local_books() -> Vec<PathBuf> {
    let Ok(dir) = std::env::current_dir() else { return Vec::new() };
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut out: Vec<PathBuf> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.is_file()
                && p.extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "pdf" | "txt"))
        })
        .collect();
    out.sort();
    out.truncate(10);
    out
}

fn setup_fonts(ctx: &egui::Context) {
    // (clé, régulier, gras)
    const FONTS: [(&str, &[u8], &[u8]); 4] = [
        (
            "atkinson",
            include_bytes!("../assets/fonts/AtkinsonHyperlegible-Regular.ttf"),
            include_bytes!("../assets/fonts/AtkinsonHyperlegible-Bold.ttf"),
        ),
        (
            "lexend",
            include_bytes!("../assets/fonts/Lexend-Regular.ttf"),
            include_bytes!("../assets/fonts/Lexend-SemiBold.ttf"),
        ),
        (
            "andika",
            include_bytes!("../assets/fonts/Andika-Regular.ttf"),
            include_bytes!("../assets/fonts/Andika-Bold.ttf"),
        ),
        (
            "opendyslexic",
            include_bytes!("../assets/fonts/OpenDyslexic-Regular.otf"),
            include_bytes!("../assets/fonts/OpenDyslexic-Bold.otf"),
        ),
    ];

    let mut fonts = egui::FontDefinitions::default();
    // polices de secours d'egui (symboles, emoji) pour les caractères absents
    let fallbacks: Vec<String> = fonts.families[&FontFamily::Proportional].clone();
    for (key, regular, bold) in FONTS {
        let bold_key = format!("{key}-bold");
        fonts
            .font_data
            .insert(key.to_owned(), Arc::new(egui::FontData::from_static(regular)));
        fonts
            .font_data
            .insert(bold_key.clone(), Arc::new(egui::FontData::from_static(bold)));
        for (name, first) in [
            (format!("read-{key}"), key.to_owned()),
            (format!("read-{bold_key}"), bold_key),
        ] {
            let mut list = vec![first];
            list.extend(fallbacks.iter().cloned());
            fonts.families.insert(FontFamily::Name(name.into()), list);
        }
    }
    // l'interface reste en Atkinson Hyperlegible
    fonts
        .families
        .entry(FontFamily::Proportional)
        .or_default()
        .insert(0, "atkinson".to_owned());
    ctx.set_fonts(fonts);
}

fn setup_style(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Dark);
    ctx.style_mut_of(egui::Theme::Dark, |style| {
        style.text_styles = [
            (TextStyle::Heading, FontId::proportional(22.0)),
            (TextStyle::Body, FontId::proportional(16.0)),
            (TextStyle::Button, FontId::proportional(16.0)),
            (TextStyle::Small, FontId::proportional(13.0)),
            (TextStyle::Monospace, FontId::monospace(14.0)),
        ]
        .into();
        style.spacing.button_padding = vec2(12.0, 5.0);
        style.spacing.item_spacing = vec2(8.0, 6.0);
        let v = &mut style.visuals;
        v.panel_fill = BG;
        v.window_fill = PANEL;
        v.extreme_bg_color = Color32::from_rgb(0x0c, 0x0d, 0x10);
        v.faint_bg_color = Color32::from_rgb(0x1e, 0x21, 0x27);
        v.window_stroke = Stroke::new(1.0, FAINT);
        v.window_corner_radius = CornerRadius::same(10);
        v.selection.bg_fill = HIGHLIGHT_BG;
        v.hyperlink_color = ACCENT;
        v.widgets.noninteractive.fg_stroke.color = Color32::from_rgb(0xC8, 0xCA, 0xCF);
        v.widgets.inactive.weak_bg_fill = Color32::from_rgb(0x23, 0x26, 0x2d);
        v.widgets.inactive.bg_fill = Color32::from_rgb(0x23, 0x26, 0x2d);
        v.widgets.hovered.weak_bg_fill = Color32::from_rgb(0x2c, 0x31, 0x3a);
        v.widgets.hovered.bg_fill = Color32::from_rgb(0x2c, 0x31, 0x3a);
        v.widgets.active.weak_bg_fill = Color32::from_rgb(0x34, 0x3a, 0x45);
    });
}

/// Petite icône : deux repères et une lettre rouge au centre.
pub fn icon() -> egui::IconData {
    const N: usize = 64;
    let mut rgba = vec![0u8; N * N * 4];
    for y in 0..N {
        for x in 0..N {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            // carré arrondi
            let r = 14.0;
            let dx = (fx - fx.clamp(r, N as f32 - r)).abs();
            let dy = (fy - fy.clamp(r, N as f32 - r)).abs();
            if dx * dx + dy * dy > r * r {
                continue;
            }
            let mut c = [0x16, 0x18, 0x1d, 0xff];
            let line = (y == 16 || y == 47) && (10..54).contains(&x);
            let notch = (31..33).contains(&x) && ((16..21).contains(&y) || (43..48).contains(&y));
            let letter = (28..36).contains(&x) && (25..39).contains(&y);
            let text = (28..36).contains(&y) && ((12..26).contains(&x) || (38..52).contains(&x));
            if line || notch {
                c = [0x6a, 0x70, 0x7c, 0xff];
            }
            if text {
                c = [0xe8, 0xe6, 0xe3, 0xff];
            }
            if letter {
                c = [0xff, 0x4b, 0x3e, 0xff];
            }
            rgba[(y * N + x) * 4..(y * N + x) * 4 + 4].copy_from_slice(&c);
        }
    }
    egui::IconData {
        rgba,
        width: N as u32,
        height: N as u32,
    }
}
