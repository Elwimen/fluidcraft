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
- [ ] Line bends (waypoints) editable in the UI
- [ ] Roller-lever limit valves actuated by a cylinder's position (labels / marks)
- [ ] Pressure regulator, FRL service unit, time-delay valve, quick-exhaust valve
- [ ] Displacement-step and state diagram panel
- [ ] Multi-select, copy/paste, rubber-band selection
- [x] Web build (wasm, WebGL2) with browser open/save and local autosave

## M2: electro-pneumatics
Relay/ladder layer: 24 V supply, switches, relays, solenoid valves, limit switches,
proximity sensors, timers, counters.

## M3: hydraulics
Shared solver core with oil (compressibility, pump, pressure relief, motors, accumulators).

## M4: agents
CLI and MCP server driving the same `Command` set; headless simulation runs.
