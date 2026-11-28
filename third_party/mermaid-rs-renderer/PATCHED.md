# Local patch

Vendored from mermaid-rs-renderer 0.3.1 (MIT, https://github.com/1jehuang/mermaid-rs-renderer).

Change: `std::time::Instant` is replaced by `web_time::Instant`, because
`Instant::now()` panics on `wasm32-unknown-unknown` and the renderer times its
layout phases. Behaviour on native targets is unchanged. Benches, tests and
examples were removed to keep the vendored copy small.
