---
name: elf-triage
category: pwn-re
triggers:
  - elf binary
  - pwn challenge
  - reverse engineering
  - segmentation fault
summary: Rapid offline ELF binary triage covering file architecture, security mitigations, strings, and imported symbols.
offline_ready: true
---

# ELF Binary Triage SOP

## Objective
Extract actionable binary attack surface (architecture, NX/PIE/Canary/RELRO mitigations, dangerous imports, and embedded strings) into compact summaries.

## Standard Operating Procedure
1. Copy or inspect the target ELF inside the workspace `scratch/` directory.
2. Run `scripts/checksec_dump.sh <binary_path>` to collect `file`, `checksec`/`readelf`, dangerous libc imports (`gets`, `strcpy`, `sprintf`, `system`, `execve`), and filtered printable strings.
3. Inspect the saved triage summary before launching `gdb`, `radare2`, or writing a `pwntools` exploit script in `scratch/`.

## Pitfalls
- Never run `strings <large_binary>` unfiltered to stdout; pipe through `grep -E` or `head` so output stays under 4KB.
- Always check whether the binary is dynamically or statically linked and stripped before picking an exploitation strategy.
