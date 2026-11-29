# Attribution

Every asset in this repository is listed here.

| Path | Title | Author | Source | Licence | Added | Modifications |
|---|---|---|---|---|---|---|
| `crates/ui-egui/src/symbols.rs` | Circuit symbols (vector, drawn in code after ISO 1219-1 conventions) | FluidCraft contributors | original work | MIT OR Apache-2.0 | 2026-11-28 | — |
| `crates/model/src/examples.rs` | Example circuits | FluidCraft contributors | original work | MIT OR Apache-2.0 | 2026-11-28 | — |
| `crates/ui-egui/src/icons.rs` | Interface icons (SVG path masters for the UI kit) | FluidCraft contributors | original work | MIT OR Apache-2.0 | 2026-11-29 | — |
| `crates/ui-egui/fonts/ibm-plex-sans/IBMPlexSans-Variable.ttf` | IBM Plex Sans (variable) | IBM Corp. | https://github.com/IBM/plex (via google/fonts; copied unmodified from SolidCraft's `crates/look/fonts`) | SIL OFL 1.1 (`OFL.txt` beside it) | 2026-11-29 | — |
| `crates/ui-egui/fonts/ibm-plex-mono/IBMPlexMono-Regular.ttf` | IBM Plex Mono Regular | IBM Corp. | https://github.com/IBM/plex (via google/fonts; copied unmodified from SolidCraft's `crates/look/fonts`) | SIL OFL 1.1 (`OFL.txt` beside it) | 2026-11-29 | — |
| `crates/ui-egui/fonts/*/OFL.txt` | Font licence texts | IBM Corp. | accompanying the fonts | SIL OFL 1.1 | 2026-11-29 | — |
| `crates/ui-egui/src/glyphs.rs` | Kit glyphs: window caption marks, cross, pin, badge, transport, brand mark (drawn in code) | FluidCraft contributors | original work | MIT OR Apache-2.0 | 2026-11-29 | — |
| `crates/agent/src/{acp,assistant}.rs`, `crates/ui-egui/src/assistant.rs` | In-app Assistant over ACP: design (bridge, gate, tool switches) | SolidCraft contributors | SolidCraft `crates/ui-egui/src/agent_chat`, `docs/design/in-app-agent-chat.md` | MIT OR Apache-2.0 | 2026-11-29 | reimplemented, much reduced |
| `crates/ui-egui/src/chrome.rs` (`fonts`) | Font set-up for the UI kit's weight families | SolidCraft contributors | SolidCraft `crates/look/src/fonts.rs` | MIT OR Apache-2.0 | 2026-11-29 | adapted |

The interface is SolidCraft's shared UI kit (`solidcraft-ui-kit`, `-theme`, `-ui-text`,
`-ui-registry`, MIT OR Apache-2.0), pinned by git revision in `Cargo.toml`. SolidCraft's icon
artwork (`solidcraft-look`) is under the SolidCraft Brand Licence and is not used; FluidCraft
draws its own icons. egui's bundled fonts remain as fallbacks (see `epaint_default_fonts`).
