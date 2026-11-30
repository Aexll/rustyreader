// ==UserScript==
// @name         FastRead RSVP — lecture rapide de la sélection
// @namespace    https://github.com/Aexll/rustyreader
// @version      1.1.0
// @description  Sélectionnez du texte puis cliquez sur « Lire » (ou Alt+R ; sans sélection, Alt+R lit le presse-papiers) : les mots défilent un par un au centre de l'écran, une lettre en rouge.
// @match        *://*/*
// @grant        GM_getValue
// @grant        GM_setValue
// @grant        GM_registerMenuCommand
// @run-at       document-idle
// @noframes
// ==/UserScript==

(function () {
  "use strict";

  // ---------------------------------------------------------------- réglages

  const MIN_WPM = 60;
  const MAX_WPM = 1500;
  const store = {
    get(key, def) {
      try {
        if (typeof GM_getValue === "function") return GM_getValue(key, def);
        const v = localStorage.getItem("fastread-" + key);
        return v === null ? def : JSON.parse(v);
      } catch (_) {
        return def;
      }
    },
    set(key, value) {
      try {
        if (typeof GM_setValue === "function") GM_setValue(key, value);
        else localStorage.setItem("fastread-" + key, JSON.stringify(value));
      } catch (_) {
        /* stockage indisponible : tant pis */
      }
    },
  };
  let wpm = store.get("wpm", 300);

  // ---------------------------------------------------------------- texte

  const QUOTES = /["“”«»„‟‹›]/g;
  const ABBREVIATIONS = ["mr.", "mrs.", "ms.", "dr.", "st.", "m.", "mme.", "mlle.", "etc.", "p."];

  /** Découpe la sélection en mots ; la ponctuation isolée ("vraiment ?") est collée au mot précédent. */
  function tokenize(text) {
    const words = [];
    const paragraphs = text
      .replace(/\r/g, "")
      // mots coupés en fin de ligne (texte copié depuis un PDF) : « lec-\nture » → « lecture »
      .replace(/(\p{L})[-­][ \t]*\n[ \t]*(\p{Ll})/gu, "$1$2")
      .split(/\n\s*\n/);
    for (const para of paragraphs) {
      const start = words.length;
      for (const raw of para.replace(/--/g, "—").split(/\s+/)) {
        const w = raw.replace(QUOTES, "");
        if (!w) continue;
        const punctOnly = !/[\p{L}\p{N}]/u.test(w);
        if (punctOnly && words.length > start) {
          words[words.length - 1].text += " " + w;
          continue;
        }
        if (punctOnly && /^[—–-]+$/.test(w)) continue; // tiret de dialogue
        words.push({ text: w, paraEnd: false });
      }
      if (words.length > start) words[words.length - 1].paraEnd = true;
    }
    for (const w of words) {
      w.orp = orpIndex(w.text);
      w.delay = delayFactor(w);
    }
    return words;
  }

  /** Lettre de fixation (Optimal Recognition Point). */
  function orpIndex(word) {
    const chars = Array.from(word);
    const isAlnum = (c) => /[\p{L}\p{N}]/u.test(c);
    const first = chars.findIndex(isAlnum);
    if (first < 0) return Math.floor(chars.length / 2);
    let last = chars.length - 1;
    while (last > first && !isAlnum(chars[last])) last--;
    const n = last - first + 1;
    const off = n <= 1 ? 0 : n <= 5 ? 1 : n <= 9 ? 2 : n <= 13 ? 3 : 4;
    return first + off;
  }

  function delayFactor(w) {
    const t = w.text;
    const core = (t.match(/[\p{L}\p{N}]/gu) || []).length;
    let d = 1;
    if (core > 7) d += Math.min((core - 7) * 0.07, 0.7);
    if (/\d/.test(t)) d += 0.3;
    const end = t.replace(/[)\]'’ ]+$/, "");
    if (/[.!?…]$/.test(end) && !ABBREVIATIONS.includes(end.toLowerCase())) d += 1.2;
    else if (/[,;:—–]$/.test(end)) d += 0.6;
    if (w.paraEnd) d += 0.8;
    return d;
  }

  // ---------------------------------------------------------------- lecteur

  const CSS = `
    :host { all: initial; }
    .overlay {
      position: fixed; inset: 0; z-index: 2147483647;
      background: #111215; color: #ECEAE6;
      font-family: "Atkinson Hyperlegible", Verdana, "Segoe UI", system-ui, sans-serif;
      display: flex; flex-direction: column; align-items: center; justify-content: center;
      user-select: none; cursor: default;
    }
    .stage { position: relative; width: min(900px, 92vw); }
    .guide { height: 1px; background: #33373f; position: relative; }
    .guide::after {
      content: ""; position: absolute; left: 50%; width: 2px; height: 14px;
      background: #555a64; transform: translateX(-1px);
    }
    .guide.top::after { top: 0; }
    .guide.bottom::after { bottom: 0; }
    .word {
      display: grid; grid-template-columns: 1fr auto 1fr;
      font-size: var(--size, 64px); line-height: 1.6; white-space: pre;
    }
    .word .pre { text-align: right; }
    .word .orp { color: #FF4B3E; }
    .word .post { text-align: left; }
    .status { margin-top: 18px; font-size: 14px; color: #8C919A; text-align: center; }
    .bar { position: absolute; left: 0; right: 0; bottom: 0; height: 4px; background: #33373f; }
    .bar > div { height: 100%; width: 0; background: #6CB6FF; }
    .help {
      position: absolute; bottom: 18px; left: 0; right: 0; text-align: center;
      font-size: 13px; color: #6b707a;
    }
    .close {
      position: absolute; top: 14px; right: 18px; font-size: 26px; color: #8C919A;
      background: none; border: none; cursor: pointer; font-family: inherit;
    }
    .close:hover { color: #ECEAE6; }
  `;

  /**
   * Crée un élément sans passer par innerHTML : les sites qui imposent les
   * « Trusted Types » (YouTube, Gmail, Google Docs…) refusent toute
   * affectation de HTML sous forme de texte, ce qui ferait planter le script.
   */
  function el(tag, attrs = {}, ...children) {
    const node = document.createElement(tag);
    for (const [k, v] of Object.entries(attrs)) node.setAttribute(k, v);
    node.append(...children);
    return node;
  }

  let reader = null; // lecteur ouvert

  function openReader(text) {
    const words = tokenize(text);
    if (!words.length) return;
    closeReader();

    const host = document.createElement("div");
    const root = host.attachShadow({ mode: "closed" });
    root.append(
      el("style", {}, CSS),
      el("div", { class: "overlay", tabindex: "-1" },
        el("button", { class: "close", title: "Fermer (Échap)" }, "×"),
        el("div", { class: "stage" },
          el("div", { class: "guide top" }),
          el("div", { class: "word" },
            el("span", { class: "pre" }), el("span", { class: "orp" }), el("span", { class: "post" })),
          el("div", { class: "guide bottom" }),
          el("div", { class: "status" })),
        el("div", { class: "help" },
          "Espace : lecture/pause · ↑↓ : vitesse · ←→ : mot (Ctrl : phrase) · +/− : taille · Échap : fermer"),
        el("div", { class: "bar" }, el("div"))),
    );
    document.documentElement.appendChild(host);

    const $ = (sel) => root.querySelector(sel);
    const overlay = $(".overlay");
    const state = {
      host, words, pos: 0, playing: false, timer: null,
      size: store.get("size", 64),
    };
    reader = state;

    function render() {
      const w = words[state.pos];
      const chars = Array.from(w.text);
      $(".pre").textContent = chars.slice(0, w.orp).join("");
      $(".orp").textContent = chars[w.orp] || "";
      $(".post").textContent = chars.slice(w.orp + 1).join("");
      // les mots très longs sont réduits pour tenir à l'écran
      const fit = Math.min(1, 22 / Math.max(chars.length, 1));
      $(".word").style.setProperty("--size", Math.round(state.size * Math.max(fit, 0.45)) + "px");
      $(".bar > div").style.width = ((state.pos + 1) / words.length) * 100 + "%";
      const left = words.slice(state.pos).reduce((s, x) => s + x.delay, 0) * 60 / wpm;
      const min = Math.max(1, Math.round(left / 60));
      $(".status").textContent =
        `${state.playing ? "" : "En pause · "}${wpm} mots/min · ${state.pos + 1}/${words.length} · reste ~${min} min`;
    }

    function schedule(extra = 0) {
      clearTimeout(state.timer);
      if (!state.playing) return;
      const ms = (60000 / wpm) * words[state.pos].delay + extra;
      state.timer = setTimeout(() => {
        if (state.pos + 1 >= words.length) {
          setPlaying(false);
          return;
        }
        state.pos++;
        render();
        schedule();
      }, ms);
    }

    function setPlaying(p) {
      if (p && state.pos + 1 >= words.length) state.pos = 0;
      state.playing = p;
      render();
      schedule(p ? 250 : 0); // petit temps d'amorce
    }

    function seek(i) {
      state.pos = Math.max(0, Math.min(words.length - 1, i));
      render();
      schedule();
    }

    const endsSentence = (w) => /[.!?…]["»”')\]]*$/.test(w.text);
    function prevSentence() {
      let i = state.pos - 1;
      if (i > 0 && endsSentence(words[i])) i--;
      while (i > 0 && !endsSentence(words[i - 1])) i--;
      seek(i);
    }
    function nextSentence() {
      let i = state.pos;
      while (i < words.length - 1 && !endsSentence(words[i])) i++;
      seek(i + 1);
    }

    function onKey(e) {
      if (reader !== state) return;
      const k = e.key;
      let handled = true;
      if (k === "Escape") closeReader();
      else if (k === " " || k === "Spacebar") setPlaying(!state.playing);
      else if (k === "ArrowUp" || k === "ArrowDown") {
        const step = e.shiftKey ? 100 : 25;
        wpm = Math.max(MIN_WPM, Math.min(MAX_WPM, wpm + (k === "ArrowUp" ? step : -step)));
        store.set("wpm", wpm);
        render();
      } else if (k === "ArrowLeft") {
        if (e.ctrlKey || e.metaKey) prevSentence();
        else { state.playing = false; seek(state.pos - (e.shiftKey ? 10 : 1)); }
      } else if (k === "ArrowRight") {
        if (e.ctrlKey || e.metaKey) nextSentence();
        else { state.playing = false; seek(state.pos + (e.shiftKey ? 10 : 1)); }
      } else if (k === "Backspace") prevSentence();
      else if (k === "+" || k === "=") { state.size = Math.min(160, state.size + 4); store.set("size", state.size); render(); }
      else if (k === "-") { state.size = Math.max(24, state.size - 4); store.set("size", state.size); render(); }
      else handled = false;
      if (handled) {
        e.preventDefault();
        e.stopPropagation();
      }
    }

    state.onKey = onKey; // appelé par le gestionnaire global handleKey
    overlay.addEventListener("click", (e) => {
      if (e.target.closest && e.target.closest(".close")) closeReader();
      else setPlaying(!state.playing);
    });
    overlay.focus();
    render();
    setPlaying(true);
  }

  function closeReader() {
    if (!reader) return;
    clearTimeout(reader.timer);
    reader.host.remove();
    reader = null;
  }

  // ---------------------------------------------------------------- déclencheurs

  function selectedText() {
    const sel = window.getSelection();
    return sel ? sel.toString().trim() : "";
  }

  // Bouton « Lire » qui apparaît près de la sélection
  const btnHost = document.createElement("div");
  const btnRoot = btnHost.attachShadow({ mode: "closed" });
  btnRoot.append(
    el("style", {}, `
      button {
        all: initial; position: fixed; z-index: 2147483646; display: none;
        font: 600 13px Verdana, "Segoe UI", system-ui, sans-serif;
        background: #1a1c21; color: #ECEAE6; border: 1px solid #33373f;
        border-radius: 8px; padding: 6px 10px; cursor: pointer;
        box-shadow: 0 4px 14px rgba(0,0,0,.35);
      }
      button:hover { background: #2b3f5c; }
      b { color: #FF4B3E; }
    `),
    el("button", { title: "Lire la sélection en mode RSVP (Alt+R)" }, el("b", {}, "▶"), " Lire"),
  );
  const btn = btnRoot.querySelector("button");
  document.documentElement.appendChild(btnHost);

  function hideButton() {
    btn.style.display = "none";
  }

  document.addEventListener("mouseup", (e) => {
    if (reader || e.composedPath().includes(btnHost)) return;
    setTimeout(() => {
      const text = selectedText();
      const sel = window.getSelection();
      if (text.split(/\s+/).length < 2 || !sel.rangeCount) return hideButton();
      const rect = sel.getRangeAt(0).getBoundingClientRect();
      const top = rect.bottom + 8 > window.innerHeight - 40 ? rect.top - 40 : rect.bottom + 8;
      btn.style.left = Math.max(8, Math.min(window.innerWidth - 90, rect.right - 60)) + "px";
      btn.style.top = Math.max(8, top) + "px";
      btn.style.display = "block";
    }, 0);
  });
  document.addEventListener("mousedown", (e) => {
    if (!e.composedPath().includes(btnHost)) hideButton();
  });
  document.addEventListener("scroll", hideButton, { passive: true });

  btn.addEventListener("mousedown", (e) => e.preventDefault()); // garde la sélection
  btn.addEventListener("click", () => {
    const text = selectedText();
    hideButton();
    if (text) openReader(text);
  });

  /**
   * Lit la sélection ; à défaut, le presse-papiers. Les sites qui dessinent
   * leur texte eux-mêmes (Google Docs) ou les lecteurs PDF ne laissent pas voir
   * la sélection : il suffit alors de copier le texte (Ctrl+C) avant Alt+R.
   * `win` est la fenêtre qui a reçu l'action : c'est elle qui a le focus,
   * condition pour que le navigateur autorise la lecture du presse-papiers.
   */
  function readSelectionOrClipboard(win) {
    const text = selectedText();
    if (text) {
      hideButton();
      openReader(text);
      return;
    }
    const tryRead = (w) => w.navigator.clipboard.readText();
    let attempt;
    try {
      attempt = tryRead(win || window);
    } catch (err) {
      attempt = Promise.reject(err);
    }
    attempt
      .catch(() => tryRead(window))
      .then((clip) => {
        if (clip && clip.trim()) openReader(clip);
        else alert("FastRead : sélectionnez du texte, ou copiez-le (Ctrl+C) puis appuyez sur Alt+R.");
      })
      .catch(() => {
        alert("FastRead : aucune sélection, et le presse-papiers n'est pas accessible.\n" +
          "Autorisez l'accès au presse-papiers pour ce site, ou sélectionnez le texte directement.");
      });
  }

  // Clavier : un seul gestionnaire, pour le lecteur ouvert et pour Alt+R
  function handleKey(e) {
    if (reader) {
      reader.onKey(e);
      return;
    }
    if (e.altKey && !e.ctrlKey && !e.metaKey && (e.key === "r" || e.key === "R" || e.code === "KeyR")) {
      e.preventDefault();
      e.stopPropagation();
      readSelectionOrClipboard(e.view);
    }
  }
  window.addEventListener("keydown", handleKey, true);

  // Certains éditeurs (Google Docs) reçoivent la frappe dans une iframe
  // invisible de même origine : on y écoute aussi le clavier.
  const hookedDocs = new WeakSet();
  function hookFrame(frame) {
    try {
      const doc = frame.contentDocument;
      if (!doc || hookedDocs.has(doc)) return;
      hookedDocs.add(doc);
      doc.addEventListener("keydown", handleKey, true);
    } catch (_) {
      /* iframe d'une autre origine : inaccessible, et c'est normal */
    }
  }
  window.addEventListener("blur", () => {
    // le focus vient de passer dans une iframe
    setTimeout(() => {
      const a = document.activeElement;
      if (a && a.tagName === "IFRAME") hookFrame(a);
    }, 0);
  });
  document.querySelectorAll("iframe").forEach(hookFrame);

  // Menu Tampermonkey
  if (typeof GM_registerMenuCommand === "function") {
    GM_registerMenuCommand("Lire la sélection ou le presse-papiers (RSVP)", () =>
      readSelectionOrClipboard(window));
  }
})();
