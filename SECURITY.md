# Security

## Reporting a problem

Please report security problems privately through GitHub: on this repository's **Security** tab,
choose **Report a vulnerability**. Please do not open a public issue for them. Include what you
found, how to reproduce it, and what it lets someone do. This is a small project run in spare
time: reports are answered as soon as possible, without a fixed schedule.

Fixes go into the latest release; older releases are not patched.

## What to look at

FluidCraft treats everything from outside as hostile input. Problems in these places matter most:

- **Circuit files** (`.fluidcraft.json`), opened from disk, pasted from the clipboard, or
  restored from the browser's storage: they are validated and size-bounded; a file that makes
  the app crash, hang or use unbounded memory is a bug worth reporting.
- **Agent control of the desktop window** (View ▸ *Allow agent control*, or `--allow-agents`):
  off by default. When on, the app listens on the loopback interface only and requires a
  256-bit token kept in a file only your user can read. Anything that reaches the window
  without that token, or from another machine, is a vulnerability.
- **The MCP server** (`fluidcraft-cli mcp`): talks JSON-RPC over standard input and output,
  works on circuits as text and has no access to files.
- **The Assistant panel:** model endpoint keys are kept in the system keychain, never in
  settings files, and are never sent over plain HTTP to another computer; the agent's tools
  only act while a message is being answered, and replacing the circuit asks first.
- **Printing:** the PDF is handed to the system print service (`lp`) as a file argument,
  without a shell; printer names are checked before use.

FluidCraft is a teaching and design aid: its simulation results are not a safety
assessment of a real machine.
