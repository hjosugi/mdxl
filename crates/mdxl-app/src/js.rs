//! The little JavaScript the editor needs: focus and caret handling for the
//! always-present cell input, the system clipboard, downloads and printing.

use dioxus::prelude::*;

/// Installed once at start-up. Messages for Rust go through `dioxus.send`.
pub const BOOT: &str = r#"
window.mdxl = {
  input() { return document.getElementById('mdxl-input'); },
  focus() {
    const el = this.input();
    if (el && document.activeElement !== el) el.focus({ preventScroll: true });
  },
  setInput(text) {
    const el = this.input();
    if (!el) return;
    el.value = text;
    if (text) {
      el.focus({ preventScroll: true });
      el.setSelectionRange(text.length, text.length);
    }
  },
  copy(text) {
    const fallback = () => {
      const t = document.createElement('textarea');
      t.value = text;
      t.style.cssText = 'position:fixed;left:-9999px;top:0';
      document.body.appendChild(t);
      t.select();
      try { document.execCommand('copy'); } catch (e) {}
      t.remove();
      this.focus();
    };
    if (navigator.clipboard && navigator.clipboard.writeText) {
      navigator.clipboard.writeText(text).catch(fallback);
    } else {
      fallback();
    }
  },
  scrollTo(x, y) {
    const s = document.getElementById('mdxl-scroller');
    if (s) s.scrollTo(x, y);
  },
  download(name, mime, b64) {
    const bin = atob(b64);
    const bytes = new Uint8Array(bin.length);
    for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
    const url = URL.createObjectURL(new Blob([bytes], { type: mime }));
    const a = document.createElement('a');
    a.href = url;
    a.download = name;
    document.body.appendChild(a);
    a.click();
    a.remove();
    setTimeout(() => URL.revokeObjectURL(url), 10000);
  },
  print(html) {
    let f = document.getElementById('mdxl-print');
    if (f) f.remove();
    f = document.createElement('iframe');
    f.id = 'mdxl-print';
    f.style.cssText = 'position:fixed;right:0;bottom:0;width:0;height:0;border:0';
    f.onload = () => { f.contentWindow.focus(); f.contentWindow.print(); };
    document.body.appendChild(f);
    f.srcdoc = html;
  },
};
document.addEventListener('paste', (e) => {
  const el = window.mdxl.input();
  if (el && e.target === el && !el.classList.contains('editing')) {
    e.preventDefault();
    dioxus.send({ t: 'paste', text: e.clipboardData.getData('text/plain') || '' });
  }
});
document.addEventListener('keydown', (e) => {
  const el = window.mdxl.input();
  const mod = e.ctrlKey || e.metaKey;
  const inField = e.target && e.target.closest && e.target.closest('input, textarea, select, [contenteditable]');
  // Keep the browser from acting on shortcuts the editor owns.
  if (mod && ['s', 'o', 'p'].includes(e.key.toLowerCase())) {
    e.preventDefault();
    if (e.target !== el) dioxus.send({ t: 'cmd', name: e.key.toLowerCase() });
    return;
  }
  // Typing with nothing focused goes to the grid.
  if (el && !inField && document.querySelector('.grid-view')) el.focus({ preventScroll: true });
});
window.addEventListener('beforeunload', (e) => {
  if (window.mdxlDirty) { e.preventDefault(); e.returnValue = ''; }
});
"#;

pub fn run(script: &str) {
    let _ = document::eval(script);
}

fn js_string(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into())
}

pub fn focus_input() {
    run("window.mdxl && window.mdxl.focus()");
}

pub fn copy_text(text: &str) {
    run(&format!(
        "window.mdxl && window.mdxl.copy({})",
        js_string(text)
    ));
}

pub fn scroll_to(x: f64, y: f64) {
    run(&format!("window.mdxl && window.mdxl.scrollTo({x}, {y})"));
}

pub fn set_dirty(dirty: bool) {
    run(&format!("window.mdxlDirty = {dirty}"));
}

#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub fn download(name: &str, mime: &str, bytes: &[u8]) {
    let b64 = mdxl_core::assets::base64(bytes);
    run(&format!(
        "window.mdxl && window.mdxl.download({}, {}, \"{b64}\")",
        js_string(name),
        js_string(mime)
    ));
}

pub fn print_html(html: &str) {
    run(&format!(
        "window.mdxl && window.mdxl.print({})",
        js_string(html)
    ));
}
