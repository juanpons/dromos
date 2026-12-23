# <img src="dromos-title.png" alt="dromos" width="472">

> from *dromos* = racing course

**dromos** is an operating system for agents: a micro-kernel, with
[drome](https://github.com/juanpons/drome)'s components running on it as separate services. It is
research: where drome fences an agent with Linux and containerd, dromos asks whether the same
guarantees can be the operating system's own.

Capabilities, lineage, the execution unit and the protocol between parts are the operating
system's own objects, where on Linux they are programs added afterwards. The
[intent](intent/INTENT.md) says what dromos will do, why, and in which stages.

<p><br><img src="dromos-d.png" alt="" width="16"><br><br></p>

## Status

**Research, with no release.** Nothing in it is usable with drome yet.

Stage 0, the walking skeleton, is built: the kernel boots in QEMU, reports over the serial port,
runs its self-checks and tells the test whether they passed.

Stage 1, the kernel's objects and its security against a hostile unit, is built: units,
capabilities, memory, calls, quotas, the stamp with lineage and labels, faults, and what a
hostile unit cannot do. Its 64 requirements are exercised by 82 scenarios, all passing in QEMU;
the kernel is about 4,000 lines of Rust against a limit of 15,000. Every push is built, audited and
tested in CI, whose first run passed on 2026-11-30. The stage was closed on 2026-11-30. The attack
run the [architecture](specs/ARCHITECTURE.md) calls for at every stage's close was accepted on
2026-11-30: a fixed sweep of calls, then seeded fuzzing, 1,000,000 probes in one boot of the debug
build by a unit with no capability, with no break reported. That is not proof that the kernel is
secure. `test/attack.sh` runs the same method, with a new seed at each boot.

Stage 2, the protocol between parts, is specified and reviewed, and not built: interfaces, typed
messages, time, devices, drivers outside the kernel, and two dromos connected.

## Build and test

Nothing is installed: dromos is built from this repository and booted in QEMU. It needs Linux or
WSL, with Rust (`rustup`) and `qemu-system-x86_64` (Ubuntu: `qemu-system-x86`):

```bash
test/boot.sh          # build, boot in QEMU, pass or fail
test/run.sh 1.8       # the scenarios of one area, 1.1 to 1.8 (needs Python with behave)
test/attack.sh        # the attack run: a unit with no capability probes the kernel
```

`QEMU=<path>` names another QEMU binary. KVM is used when `/dev/kvm` is writable.

On Windows, dromos has a WSL distribution of its own, so that its builds start nothing else:
[`tools/wsl/setup.sh`](tools/wsl/setup.sh) says how it is made. Then, from the project's folder:

```powershell
wsl -d dromos -- test/boot.sh
```

CI runs the same tests with KVM, in a WSL distribution of
its own: [`tools/ci/build-image.sh`](tools/ci/build-image.sh) says how it is made, and why so.

## Quick start

Boot it and leave the machine running:

```bash
test/boot.sh --run    # Ctrl-A X to leave
```

The kernel writes to the serial port, which is your terminal. You see its version and stage, the
memory it found, each self-check, and then its first unit start:

```
dromos 0.0.1 (stage 1)
...
check long mode active: passed
...
dromos: self-checks passed
dromos: first unit started, ...
```

The first unit is a test program, `smoke`, which exercises the kernel's calls, quotas, stamps and
faults. There is no shell and nothing to type: in stage 1 the units are test programs. drome does
not run on dromos yet, and no drome tool or job can use it.

## Documentation

The [user guide](https://github.com/juanpons/dromos/wiki/Home) is this repository's wiki:

| Page | Content |
|---|---|
| [Build and boot](https://github.com/juanpons/dromos/wiki/Build-and-boot) | Set up Linux or WSL, build, boot in QEMU, and read what the kernel writes. |
| [Concepts](https://github.com/juanpons/dromos/wiki/Concepts) | Units, capabilities, calls, quotas and the stamp, in plain words. |
| [Testing](https://github.com/juanpons/dromos/wiki/Testing) | The boot test, the scenarios of each area, the kernel's audit and the attack run. |

## Project structure

| Path | What it is |
|---|---|
| [`intent/`](intent/INTENT.md) | What dromos will do and why. |
| [`specs/`](specs/FUNCTIONAL-SPECS.md) | The functional specs, the [behaviour specs](specs/BEHAVIOUR-SPECS.md) in Gherkin and the [architecture](specs/ARCHITECTURE.md). What is open is an issue in Gitea. |
| [`code/kernel/`](code/kernel/) | The micro-kernel, in Rust (`no_std`, x86_64). |
| [`code/abi/`](code/abi/), [`code/unit/`](code/unit/) | What the kernel and a unit share, and what a unit is built with. |
| [`code/test-units/`](code/test-units/) | The units the tests boot the kernel with. |
| [`test/`](test/) | The tests; [`boot.sh`](test/boot.sh) boots the kernel in QEMU. |
| [`tools/`](tools/) | What the project is built with; `wsl/` sets up its WSL distribution. |

## The drome family

| Project | What it is |
|---|---|
| [drome](https://github.com/juanpons/drome) | Runs agentic work as a graph of models and programs, under budgets, checks and policies. |
| [agora](https://github.com/juanpons/drome/tree/main/code/crates/agora) | Holds the conversations between agents, and with you. It ships with drome. |
| [academia](https://github.com/juanpons/academia) | A tool that fine-tunes and pretrains small models. drome installs it to train models. |
| [cronica](https://github.com/juanpons/cronica) | A tool that captures a Windows computer's screen, camera and microphone. drome installs it to let a job or an assistant take photos and recordings, and talk with the person there. |
| [panorama](https://github.com/juanpons/panorama) | An Android app that lets a person holding a phone exchange photos, speech and texts with a job or an assistant. |
| [piloto](https://github.com/juanpons/piloto) | A tool that pilots a Parrot Jumping Sumo mini-drone. drome installs it to let a job or an assistant drive the drone and see through its camera. |
| **dromos** (this repository) | A research operating system for agents, on which drome's parts will run as separate services. |

**agora**, **academia**, **cronica**, **panorama** and **piloto** are MCP servers. Each can also run on
its own, outside **drome**, connected directly to your harness (Claude Code, Codex or any other MCP
client).

## Community

Issues and pull requests are welcome.

- **Ask** a question or share an idea in [Discussions](https://github.com/juanpons/dromos/discussions).
- **Report** with an issue. Say whether it is a bug, a defect in the specs or an enhancement, what
  you did, what dromos did, and what the specs say.
- **Report a security problem** [privately](https://github.com/juanpons/dromos/security/advisories/new), not
  in an issue.
- **Change** the specs before the code. This project is spec-driven: an enhancement starts as a
  question, in an issue, then becomes functional and behaviour specs in [`specs/`](specs/), then
  tests, then code.
- **Check** before a pull request: the boot test, the scenarios of every area and
  `python3 tools/kernel_audit.py` must pass.

Contributions are accepted under the project's license.

## License

[Apache License 2.0](LICENSE). Third-party code this repository carries is listed in [NOTICE](NOTICE).
