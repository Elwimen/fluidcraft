# FluidCraft roadmap

## M1: pneumatics core (in progress)
- [x] Circuit model with ports, lines, validated commands and undo
- [x] Lumped-parameter solver: ISO 6358 flow, isothermal volumes, piston dynamics with
      friction and end stops, spring return
- [x] Components: supply, 3/2 and 5/2 valves (pushbutton, lever, pilot, double pilot),
      single- and double-acting cylinders, one-way flow control, throttle, check valve,
      shuttle (OR), two-pressure (AND), gauge, junction
- [x] Editor: library, place, move, rotate, wire, delete, zoom, pan, properties
- [x] Live simulation: animated spools and pistons, pressure-coloured lines, gauges,
      open-port leak warning, speed control
- [x] Save / open `.fluidcraft.json`, built-in examples
- [x] Line bends: drag a segment; reset route
- [x] Roller limit valves operated by named marks on a cylinder's stroke
- [x] Pressure regulator (relieving), air service unit, relief valve, sequence valve,
      time-delay valve (NC / NO), quick-exhaust valve, piloted check valve, silencer, plug,
      flow meter, semi-rotary actuator, air motor
- [x] Adjustable: valve nominal flow, pilot switching pressure, check cracking pressure,
      compressor delivery, cylinder end cushions, external force, through rod
- [x] Vacuum: ejector, suction cup (click to place a workpiece), vacuum switch
- [x] Spring-extend single-acting, rodless, multi-position cylinders; fluidic muscle
- [x] Orifice, nozzle, shut-off valve, double one-way flow control, pilot-to-close check,
      non-relieving regulator, 2-way pressure-control valves (opening / closing)
- [x] Air preparation (filter with manual / automatic drain, separator, lubricator, dryer,
      cooler), manifold, two-hand control block, stepper modules, pneumatic counter,
      proportional 5/3 valve and pressure regulator (command set live)
- [x] Analog control signals wired to proportional valves (M6)
- [x] Displacement-step diagram panel (cylinders, optionally valves; kept after stopping)
- [x] Configurable directional valve: 2/2, 3/2, 4/2, 5/2, 5/3 (closed / exhausted /
      pressurised centre), actuators per side (pushbutton, lever, roller, pilot, spring),
      detent, exhaust fittings (plain, silencer, throttled, plugged)
- [x] Live settings while simulating; switch valves by hand and single-step while paused
- [x] State diagram: positions, pressures, vacuum, flow, speed, counts, switching states;
      rows chosen in Show rows; CSV export
- [x] Rubber-band and Shift-click multi-select, group move, copy / cut / paste / duplicate
- [x] Web build (wasm, WebGL2) with browser open/save and local autosave

## M2: electro-pneumatics
- [x] 24 V ladder layer: rails, NO / NC contacts (pushbutton, latching, relay, limit),
      pressure switch, relay and timer relay coils, valve solenoids, lamps, short detection
- [x] Air reservoir; long / capillary tube (laminar, distributed volume)
- [ ] Proximity sensors, counters, electrical diagram numbering (current paths, contact
      tables under coils)

## M3: hydraulics (done)
Shared solver core with oil: the medium is worked out per network, nearly incompressible oil (bulk
modulus), turbulent orifice flow with a laminar region, pumps as flow sources.
- [x] Power unit, pump, tank, accumulator, pressure-compensated flow control
- [x] 4/3-way valves with closed, tandem, float and open centres
- [x] Hydraulic symbols (filled triangles, tanks at return ports), P/T/A/B port names
- [x] Hydraulic library and examples; gauges and colours scaled for 100+ bar
- [x] Checked in the browser by eye (symbols, library, examples)
- [x] Counterbalance valve, pilot-operated relief (vent port X: plugged, unloading,
      remote), variable pump, pressure-compensated pump, regenerative circuit example,
      oil cushions checked (no pressure spike)
- [x] Mixed media in one circuit: each network is air or oil (from its supplies, tanks
      and converters); air-oil tank and pressure intensifier join them; air wired straight
      into oil is reported. Library switch Pneumatic / Hydraulic works in any circuit.
      Examples: air-over-oil feed, intensifier clamp

## M5: in-app Assistant
- [x] Assistant panel (desktop): a coding agent the user already has (Claude Code via
      `claude-agent-acp`, OpenCode, Codex, Gemini CLI) over ACP, under the user's own login;
      FluidCraft stores no keys. The agent's own shell / file / web tools are off; it gets one
      MCP server bridged to the window through the Assistant's own endpoint. Tools run only
      during a message; replacing the circuit asks first; one undo step per message; Stop.
- [x] Direct model APIs: OpenAI-compatible (OpenAI, Ollama, LM Studio, any URL) and
      Anthropic-compatible endpoints, FluidCraft running the tool loop through the same gate;
      keys in the system keychain, never over plain http to another computer; presets
- [x] Model picker (endpoint's list), ACP agents' own options (configOptions, legacy
      models / modes), Markdown answers, Attach selection, pop-out window
- [x] Streaming answers from endpoints (server-sent events, both protocols)
- [ ] Images of the sheet for the model

## M6: electrical extras, remaining groups, analog control
- [x] Current-path numbers and contact tables under relay / counter coils (View > Current
      paths); proximity sensors (magnetic reed, inductive, capacitive, optical) switching at
      cylinder marks; electrical counter (count A1/A2, reset R1/R2, contacts by label);
      off-delay timer relay in the library
- [x] Remaining pneumatic groups: 3-fold shuttle (OR) and two-pressure (AND) groups, step
      sequencer (2-8 steps in one block), condensate drains, two-piston (tandem) cylinder,
      rodless drive with a mounted 5/2 or 5/3 valve
- [x] Analog control: analog signal wires (own domain), setpoint, analog pressure / position /
      flow sensors, PID controller, analog comparator (24 V contact); proportional valve and
      regulator take a U input; example: closed-loop position control

## Later (noted 2026-11-28)
- Compare timings and behaviour against a reference simulator under Wine (behaviour only).
- Adiabatic option for air (stiffer cushions, temperature effects).

## M4: agents (done)
- [x] `fluidcraft-agent`: headless session (editor + simulation), tools, MCP server (JSON-RPC 2.0
      over stdio): examples, library, inspect, add/connect/execute/undo, simulate start / run /
      operate / read / stop, state diagram CSV. Circuits travel as text; no file access.
- [x] `fluidcraft-cli`: `mcp`, `examples`, `example NAME -o FILE`, `inspect FILE`,
      `run FILE --seconds S --press LABEL@T --release LABEL@T --csv OUT`
- [x] Live control of the desktop window: Settings > Allow agent control (or
      `fluidcraft --allow-agents` for one run) listens on loopback with a 256-bit token in a
      user-only control file; MCP `attach_window` / `detach_window`. Edits show at once and
      share the window's undo history; simulation start/stop go through the window.
- [x] set_parameters (any parameter while editing; live settings while simulating, refused
      otherwise), pause / resume the window, set_valve_position, simulate_run as step
