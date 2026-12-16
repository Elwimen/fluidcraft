# FluidCraft: instructions for agents

FluidCraft is a clean-room, pure-Rust pneumatic (later hydraulic and electrical) circuit
designer and simulator, a sibling of the other Craft apps. It is inspired by the workflow of
classic educational fluid-power simulators, with a modern egui UI.

## Hard rules
- **Clean room.** Learn from observed behaviour, public standards (ISO 1219, ISO 5599,
  ISO 6358) and textbook physics. Never copy another product's code, symbols, bitmaps, text,
  component libraries, example circuits or help files. The installers in `original/` are
  for running and observing the old application only (see "Observing the reference apps").
- **Never crash.** No `unwrap`/`expect`/`panic!`/`unreachable!`/`todo!`/`unimplemented!`
  or `unsafe` in non-test code. Every crate root carries the `deny` block and
  `#![forbid(unsafe_code)]`. Input (files, UI, future MCP commands) is hostile: validate,
  bound sizes, use `get()` for indices derived from input. Crash fixes come with a test.
- **Everything is a command.** Circuit edits go through `fluidcraft_model::Command` and
  `Editor`, so undo, files, and later CLI/MCP all share one path.
- **Layering.** `model` (no GUI, no sim) ← `sim` (no GUI) ← `agent` (headless session, tools,
  MCP; no GUI) and `ui-egui` (no file dialogs, builds for wasm) ← `apps/fluidcraft-cli`,
  `apps/fluidcraft` (desktop: eframe + rfd) and `apps/fluidcraft-web`
  (browser: eframe web runner, file picker, downloads, local-storage autosave).
- **Runs in the browser.** Everything below the apps must build for
  `wasm32-unknown-unknown`: no threads, no `std::fs`, no native-only crates.
- **Assets.** Symbols are drawn as vectors in `crates/ui-egui/src/symbols.rs`. Any added
  asset is original or openly licensed and gets a row in `ATTRIBUTION.md`.
- **Interface**: SolidCraft's shared UI kit (`solidcraft-ui-kit`, `-theme`, `-ui-text`,
  `-ui-registry`, MIT OR Apache-2.0), pinned by git revision with the matching `egui-wgpu` /
  `winit` patches; window chrome in `crates/ui-egui/src/chrome.rs`. Never depend on
  `solidcraft-look` or copy SolidCraft icon SVGs: they are under the SolidCraft Brand Licence.
  FluidCraft's icons are its own (`crates/ui-egui/src/icons.rs`).
- **Colours** come from `Theme` tokens (`crates/ui-egui/src/theme.rs`), which follow the kit's
  `solidcraft_theme::Tokens` for everything that is not circuit-specific.
- **Licences.** Dependencies must be MIT, Apache-2.0, BSD, ISC, Zlib, OFL or CC0/CC-BY.
  No GPL/LGPL/AGPL code, not even reading it.
- Commits: no agent attribution lines.

## Checks before every commit
```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo clippy -p fluidcraft-web --target wasm32-unknown-unknown -- -D warnings
```

Web build: `cd apps/fluidcraft-web && ~/.cargo/bin/trunk serve` (Rust Trunk, installed with
`cargo install trunk --locked`; on this kind of setup another program called `trunk` may
come first on `PATH`). Output for hosting: `trunk build --release` → `dist/web/`.

## Observing the reference apps
`original/` (gitignored, never committed) holds installers of a classic educational simulator
that the user owns. Never name that product in tracked files (code, docs, commits).
Allowed: run them under Wine and record behaviour (what happens, timings, UI flow) in
`observe/` (gitignored) as our own notes and screenshots. A light look at the binaries
and data files is allowed **only** when behaviour cannot be reproduced by observation, and
then only to write down *facts* (a file layout, a default value), never code, never
symbol artwork, text or library data. Note in the commit when a fact came from there.

## Where things are
| Area | Path |
|---|---|
| Components, ports, parameters | `crates/model/src/component.rs` |
| Document, file format, validation | `crates/model/src/document.rs` |
| Commands, undo | `crates/model/src/command.rs` |
| Network build, integration | `crates/sim/src/lib.rs` |
| ISO 6358 flow | `crates/sim/src/flow.rs` |
| Valves, cylinders, logic, reservoir, tube | `crates/sim/src/parts.rs` |
| 24 V control circuit | `crates/model/src/electric.rs`, `crates/sim/src/electric.rs` |
| Configurable valve | `crates/model/src/valve.rs` |
| Analog signals (setpoints, sensors, PID, relay autotune) | `crates/sim/src/analog.rs`, `crates/ui-egui/src/autotune.rs` |
| Current paths, contact tables | `crates/model/src/electric.rs` (`CurrentPaths`) |
| Symbols | `crates/ui-egui/src/symbols.rs` |
| Sheet interaction | `crates/ui-egui/src/canvas.rs` |
| Library and properties panels | `crates/ui-egui/src/panels.rs` |
| Example circuits (files, compiled in) | `examples/{pneumatics,hydraulics,control}/`, listed in `crates/model/src/examples.rs` |
| Agent tools, MCP server | `crates/agent/src/{tools,mcp,session}.rs` |
| Command line | `apps/fluidcraft-cli/src/main.rs` |
| Window chrome (UI kit), title bar, glyphs | `crates/ui-egui/src/{chrome,glyphs}.rs` |
| Live window control (loopback, token) | `crates/agent/src/live.rs`, `apps/fluidcraft/src/control.rs` |
| In-app Assistant: ACP client, panel, gate | `crates/agent/src/{acp,assistant}.rs`, `crates/ui-egui/src/assistant.rs` |


## Shared builds (all *Craft projects under ~/code)
Every cargo build under `~/code` goes through a shared compiler cache (sccache), and the
*Craft projects share one disk: read `~/code/CRAFT-SHARED-BUILD.md` before building or
cleaning. Build from inside this repository (cargo finds `~/code/.cargo/config.toml` from the
working directory), keep `CARGO_INCREMENTAL=0`, clean only this project's `target`, and check
`df -h /home` before long builds.
