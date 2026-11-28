# FluidCraft

**Design and simulate pneumatic circuits.** An open-source, pure-Rust fluid power simulator
in the spirit of the classic educational simulators: draw a circuit from ISO 1219 symbols,
press Start, and operate the valves while pistons move and lines light up with pressure.

Status: early. Milestone 1 (pneumatics core) is in progress; see [ROADMAP.md](ROADMAP.md).

## Run

```bash
cargo run -p fluidcraft                       # opens the first example
cargo run -p fluidcraft -- my.fluidcraft.json
```

Linux needs the usual windowing development packages (Wayland or X11, xkbcommon).

### In the browser

```bash
rustup target add wasm32-unknown-unknown   # or your distro's wasm package
cargo install trunk --locked
cd apps/fluidcraft-web && trunk serve       # http://127.0.0.1:8782
```

`trunk build --release` writes a static site to `dist/web/` that any web server can host.
In the browser, Open uses the file picker, Save downloads the circuit, and the current
circuit is kept in the browser's local storage between visits.

## Use

- Pick a component in the **Library** and click the sheet to place it (Shift keeps placing).
- Drag from one port to another to lay a line. A red ring marks a port with no line: in the
  simulation it is open to atmosphere.
- **R** or double-click rotates, **Del** deletes, **Ctrl+Z / Ctrl+Y** undo and redo, scroll
  zooms, dragging with the middle or right button pans.
- Drag on the empty sheet to select several components; Shift-click adds or removes one,
  **Ctrl+A** selects all. Dragging any selected component moves the whole selection.
- **Ctrl+C / Ctrl+X / Ctrl+V / Ctrl+D** copy, cut, paste (at the pointer) and duplicate,
  lines included. The clipboard holds text, so circuits paste between windows and tabs.
- Drag a segment of a line to move it; **Reset route** in the line's properties undoes bends.
- Drop the end of a new line onto an existing line to branch off it, or drop a junction
  from the library onto a line: the line is split through a junction.
- **Electrical control (24 V):** +24 V and 0 V rails, contacts (NO / NC) operated by a
  pushbutton, a latching switch, a relay (by label, e.g. `K1`) or a cylinder mark (limit
  switch), pressure switches, relay coils with on / off delay (timer relays), valve
  solenoid coils (`Y1`, operating valves whose actuator is *Solenoid Y1*) and lamps. Wires
  at +24 V turn red; a short circuit is reported. Air and electrical lines never mix.
- **Pressure and flow valves:** relieving pressure regulator and air service unit, relief
  valve, sequence valve, time-delay valve (NC / NO), quick-exhaust valve, piloted check
  valve, silencer, blanking plug and flow meter. Actuators include cylinders with end
  cushions, external force and through rod, a semi-rotary actuator and an air motor.
  Vacuum: ejector, suction cup (click it while simulating to put a workpiece on it) and
  vacuum switch; vacuum lines are drawn green. Also orifice and nozzle, shut-off valve,
  double one-way flow control, pilot-to-close check valve, non-relieving regulator,
  2-way pressure-control valves, spring-extend, rodless and multi-position cylinders and
  a fluidic muscle; air preparation units and a manifold; two-hand control block, stepper
  modules (sequence controllers) and a pneumatic counter; proportional 5/3 valve and
  pressure regulator. File ▸ Examples ▸ *Component overview* shows the whole library.
- **Air reservoir** (a volume) and **tube** (length and bore: a long or capillary line
  that delays and smooths pressure changes).
- **F5** starts or stops the simulation; **Space** pauses. While it runs, click and hold a
  pushbutton valve, or click a lever valve to toggle it. A valve with manual actuators on
  both sides is operated on the side you click.
- While simulating, click any component to select it: **Live settings** in Properties change
  supply pressure, throttle and flow-control openings, exhaust fittings (including the
  damping opening of a throttled exhaust), cylinder load and spring at once. Structural
  changes (way type, actuators, bore, stroke) need the simulation stopped.
- **Paused**, click a box of any valve to switch the valve to that position; **Step**
  advances 10 ms at a time. On resume, springs, pilots and rollers take over again.
- Select a valve to configure it: way type (2/2 … 5/3), the actuators on each side, detent,
  and what each open exhaust port is fitted with (plain, silencer, throttled, plugged).
- Give a cylinder **marks** (for example `A1-` at 0 mm and `A1+` at full stroke); a roller
  valve with the same mark label switches while the rod is there.
- The **state diagram** under the sheet plots every component state over time while
  simulating: cylinder and valve positions, pressures, vacuum, flows, motor speeds,
  counts and switching states of contacts, coils and lamps, each on its own scale. Pick
  the rows in *Show rows*, export everything as CSV, and it keeps the last run after Stop.

## Hydraulics

File ▸ *New hydraulic circuit* switches the library to hydraulics: power unit (pump with
relief and tank), pump, tank, accumulator, 4/3-way valves with closed, tandem, float and
open centres, pressure relief / reducing / sequence valves, check and piloted check
valves, throttles, pressure-compensated flow control, cylinders and a hydraulic motor.
Valve ports read P, T, A, B. Oil is nearly incompressible (effective bulk modulus
700 MPa) and flows through orifices by `Q = Cd·A·√(2Δp/ρ)`; a cylinder moves at pump
flow ÷ piston area. Examples: *Hydraulic cylinder*, *Hydraulic motor*.

## How the simulation works

Each group of connected ports is a volume of air; cylinder chambers are volumes that change
with the piston. Valves, throttles and fittings are restrictions with an ISO 6358 sonic
conductance. Air is an ideal gas at constant temperature, integrated at 10 µs steps.
Pistons have mass, seal friction and end stops. Details: `crates/sim/src/lib.rs`.

## Licence

MIT OR Apache-2.0. Symbols and examples are original work; see [ATTRIBUTION.md](ATTRIBUTION.md).
FluidCraft is independent and not affiliated with any maker of fluid power equipment or software.
