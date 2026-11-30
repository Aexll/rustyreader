#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod book;
mod dialogue;
mod shortcut;
mod source;

use std::path::PathBuf;

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().skip(1).collect();

    // Mode diagnostic : `fastread --dump livre.pdf` affiche le découpage et les dialogues détectés.
    if args.first().map(String::as_str) == Some("--dump") {
        if let Some(path) = args.get(1) {
            dump(PathBuf::from(path));
        }
        return Ok(());
    }

    let initial = args.first().map(PathBuf::from);

    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("FastRead")
            .with_inner_size([1100.0, 720.0])
            .with_min_inner_size([560.0, 380.0])
            .with_drag_and_drop(true)
            .with_icon(app::icon()),
        ..Default::default()
    };
    eframe::run_native(
        "FastRead",
        options,
        Box::new(move |cc| Ok(Box::new(app::FastReadApp::new(cc, initial)))),
    )
}

fn dump(path: PathBuf) {
    use book::Voice;
    let doc = match source::load(&path) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("{e}");
            return;
        }
    };
    let book = book::Book::build(doc);
    println!(
        "# {} — {} mots, {} paragraphes, {} chapitres",
        book.title,
        book.words.len(),
        book.paragraphs.len(),
        book.chapters.len()
    );
    for (i, p) in book.paragraphs.iter().enumerate() {
        let mut line = String::new();
        let mut cur: Option<Voice> = None;
        for w in &book.words[p.start..p.end] {
            if cur != Some(w.voice) {
                match w.voice {
                    Voice::Narration => line.push_str(" ‹"),
                    Voice::Heading => line.push_str(" ## "),
                    Voice::Speech(s) => {
                        let name = s
                            .map(|s| book.speakers[s as usize].name.as_str())
                            .unwrap_or("?");
                        line.push_str(&format!(" [{name}] "));
                    }
                }
                cur = Some(w.voice);
            }
            line.push_str(&w.text);
            line.push(' ');
        }
        println!("{i:5} |{line}");
    }
    println!("\n# Personnages");
    let mut sp: Vec<_> = book.speakers.iter().filter(|s| s.lines > 0).collect();
    sp.sort_by_key(|s| std::cmp::Reverse(s.lines));
    for s in sp {
        println!("{:5}  {}", s.lines, s.name);
    }
}
