# Design of the page

**Use.** Someone opens a link, without instructions and often without knowing what RISC-V is. Within a minute they should have clicked a character and seen where it came from. A second reader is a systems programmer who will test the claims, set breakpoints and read addresses. The page has one screen for both, dense on the right for the second and explained in sentences for the first.

**Idea.** A studio tape machine. The subject is a recording that can be wound back, resumed elsewhere and spliced, and tape recorders have had words and controls for that since the 1950s: takes, head, leader, counter, transport keys. The page borrows their arrangement. The deck lies along the bottom with its strip of tape, white track sheets lie above it on a grey faceplate, and a mechanical counter gives the position. Two other directions were set aside: tree rings, which show the past well and give nothing to operate, and a chart recorder, which pushed the terminal into the background.

**The tape is a measurement.** Its height is the number of memory pages written, its light part the share of user programs, both taken from the running machine. Boot, idle time and the busy loop of an example program can be told apart by eye.

**Colours.** Each has one job.

| Name | Value | Role |
| --- | --- | --- |
| Faceplate | `#d5d8d6` | page background |
| Track sheet | `#fcfdfc` | terminal, code, lists |
| Ink | `#1c1f1e` | text |
| Leader blue | `#14508f` | anything that can be acted on |
| Head red | `#c8301a` | the instant on display, nowhere else |
| Oxide | `#5b3423` | the tape |

The terminal is dark ink on white because the page distinguishes two inks: black for what has been sent at this instant, grey for what the machine will send later. On white the difference is clear and both stay readable (the grey has a contrast of 4.7 to 1).

**Type.** Archivo for the interface, slightly expanded in the name and condensed in key labels, as on engraved equipment. Commit Mono for what comes out of the machine: terminal, code, registers. Labels, times and sentences are never in monospace.

**Movement.** One: when a character is clicked, the terminal unprints itself and the head runs back to that instant in 0.4 s. It shows which way the machine went. With reduced motion the page jumps there.

**Behaviour.** The terminal takes the keyboard without being clicked first. The tape is a slider: arrow keys move by one instruction. Nothing depends on hovering. Below 1100 pixels the inspector moves under the terminal and the deck stays at the bottom of the window. Below 700 pixels terminal lines fold, so that no text has to be shrunk or scrolled sideways.

**Checked** in a Chromium browser at 1440, 1280, 1024 and 375 pixels, by keyboard, with reduced motion, in both languages.
