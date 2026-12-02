# FluidCraft examples

Ordinary FluidCraft circuit files, grouped by topic. FluidCraft compiles them in (File ›
Examples, `fluidcraft-cli examples`, the agents' `list_examples`), and each one also opens
like any other circuit, so you can edit it and save your own copy.

| Folder | What is in it |
|---|---|
| `pneumatics/` | Basic air circuits: direct and indirect control, speed control, logic, reciprocation, time delay, vacuum, electro-pneumatics |
| `hydraulics/` | Oil circuits: valves and cylinders, motors, counterbalance, regenerative circuit, pumps, air-over-oil, intensifier |
| `control/` | Controllers and signal blocks with air or oil: PID (with ramp and command limit), two-point, three-point, lag (PT1) |

To add an example, save the circuit as `<folder>/<name>.fluidcraft.json` and add a row for it
to `FILES` in `crates/model/src/examples.rs`; a test checks that every file here is listed.
