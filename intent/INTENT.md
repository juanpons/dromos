# dromos — intent

**Status: draft, not yet verified by the owner.** First drafted by claude-fable-5-2 at the
owner's direction, 2026-11-28, from the owner's statement of the project and two decisions made
the same day (see "Decided"). Rests on drome's [INTENT.md](https://github.com/juanpons/drome/blob/main/intent/INTENT.md) and
[ARCHITECTURE.md](https://github.com/juanpons/drome/blob/main/specs/ARCHITECTURE.md), which it does not replace.

## The bet

drome's premise is that most agent failures are harness failures. dromos adds a second one:
**what a harness guarantees is only as strong as the layer that enforces it.** drome fences an
agent with parts that were built for something else — a Linux kernel, containerd, a network
namespace, a socket's file permissions — and each guarantee is drome's code holding those parts
in the right position. A guarantee kept that way is a configuration, and a configuration can be
wrong without anything failing.

dromos makes the guarantees the operating system's own objects. An agent has no ambient
authority because the kernel has none to give, not because a proxy was placed in front of it.

This is falsifiable: if the guarantees drome already keeps cannot be stated as kernel objects
without the kernel growing past what one person can read and review, the micro-kernel is the
wrong layer and drome on Linux is the better product.

## What dromos is

An operating system for agents: a micro-kernel, and drome's components running on it as
separate services that hold only the capabilities they were given.

Four things are native to it, where on Linux they are programs added afterwards:

| Native in dromos | What it replaces | What that buys |
|---|---|---|
| **Capabilities** — every reference to anything is an unforgeable handle the kernel checks | Users, groups, file modes, network namespaces, the fence drome builds around a unit | "Nothing comes out unless the manifest says so" is how the system works, not a rule that is enforced |
| **Lineage** — every message between two parts carries who sent it, under which attempt, with which labels, and the kernel stamps it | drome's job log being told what happened by the parts it trusts | A record cannot be skipped by the part it is about; labels follow data because the kernel moves both |
| **The unit** — the kernel's own bounded share of CPU and memory, with its capabilities and its lineage identity | containerd, cgroups, the container image as the unit of isolation | Limits and placement are scheduling facts, read and enforced in one place |
| **The protocol** — one typed call between any two parts, described by an interface the caller holds a capability to | MCP for tools, drome's unit protocol, its HTTP API, device drivers' own conventions | A tool, a driver, a model and another dromos are reached the same way |

### The protocol is closer to a driver than to MCP

MCP describes a tool to a model in prose and trusts a process to behave. A dromos interface is
what a driver's is: a typed contract, held as a capability, that the kernel can route, meter,
label and revoke without understanding the payload. Three consequences are intended:

- **A tool and a device are the same kind of thing.** A disk, a GPU, a model endpoint and a
  web search are each a service behind an interface. What differs is what they hold.
- **Local and remote are the same call.** A capability may name a service in another dromos.
  The transport changes; the contract, the lineage stamp and the labels do not. Several dromos
  connected this way are one system with several kernels.
- **MCP stops at the edge.** Inside dromos nothing speaks MCP. Where dromos meets what does,
  an edge service translates, in the manner of an ingress and an egress (see below).

### The edge: MCP in, MCP out

Added at the owner's direction, 2026-11-28. A session drives drome over MCP today, and it must
drive dromos the same way; most tools that exist are MCP servers. Both are met by one kind of
part, placed between dromos and the outside as an ingress and an egress are placed in front of
a cluster:

| | Direction | What it does |
|---|---|---|
| **Ingress** | A session's MCP client → dromos | Serves the MCP standard current at the time — tools, resources, tasks, the skills drome serves — and turns each request into a call on a dromos interface, made with the capabilities of the member it authenticated, never its own |
| **Egress** | dromos → an outside MCP server | Presents the server as a dromos interface, so that a caller cannot tell it from a native tool; holds the network capability and the credential that one server needs, and nothing else |

- **The edge is a service, not the kernel.** It is replaced when the MCP standard changes,
  without anything behind it changing. Following the standard is its whole job.
- **It holds no rules.** As drome's surfaces hold none today: admission, policy and labels are
  applied behind it, to the dromos call it makes.
- **Lineage crosses it.** A call that came in through the ingress is stamped as made by that
  member through that edge; a call that left through the egress is recorded as an effect on
  the outside, with what it carried.
- **The same place serves other protocols.** drome's HTTP API and the CLI, and a model
  endpoint's own API, are edges of the same kind.

### The micro-kernel is also the hypervisor

Sharing a server's CPU and memory between units is the kernel's job. Running a Linux guest is
the same job with hardware virtualization, so it is the same component, not a product placed
beneath or beside the system.

## Decided

Decided by the owner, 2026-11-28.

| Question | Chosen | What else was considered |
|---|---|---|
| **What the kernel is built on** | A new capability-based micro-kernel in Rust, x86_64 first, seL4-like in design | seL4 itself: a formal proof, but lineage and quotas would live outside the kernel. A fork of an existing Rust kernel: fastest to boot, POSIX-shaped |
| **What runs in a unit** | Native dromos processes, and Linux microVMs for what cannot be native yet. Native only is the destination | Native only from the start: existing program images, Python and GPU training would not run. WebAssembly components: no GPU |

### What makes "native only, later" cheap

- **One unit contract, two backends.** A native process and a microVM both fill the kernel's
  unit. Admission, policy, labels and the job log cannot tell which is running.
- **A guest speaks only the protocol.** A Linux guest has no network and no disk of its own;
  its one way out is a virtio channel that carries the protocol.
- **What is trusted is native from the first day.** The job log, the store, the model gateway,
  the tool proxy, the checker and the drivers never run in a guest.
- **The move is a policy.** A workload leaves the guest when it has a native port. When the
  last one has, the base policy stops admitting microVM units.

GPU work is expected to be the last to move: vendor drivers exist for Linux alone, so training
and local inference run in a guest with the GPU passed through until dromos has its own path.

## What is kept from drome

Everything drome guarantees, and its objects: the declared job, the lineage-tracked DAG, the
sealed acceptance contract, the receipt, budgets, layered policies and labels, derivation and
effect tasks, agora and academia. dromos changes what enforces them, not what they are.
drome's behaviour specs are the acceptance test: dromos is drome when they pass on it.

What does not carry over unchanged is the code. drome is about 50,000 lines of Rust on the
standard library, a database and containerd. Each component is moved as a service on the
protocol, in an order the specs will set.

## Stages

Each stage is testable before the next exists.

| Stage | Runs on | Shows |
|---|---|---|
| **0. Walking skeleton** | QEMU | The kernel boots, reports over serial, runs its self-checks and tells the test whether they passed |
| **1. The kernel's objects** | QEMU | Memory, threads, capabilities, calls between two units, quotas; lineage stamped on every call |
| **2. The protocol** | QEMU | Interfaces as capabilities; a first driver (serial, then virtio) outside the kernel; two dromos connected |
| **3. The microVM unit** | QEMU with nested virtualization | A fenced Linux guest whose only way out is the protocol |
| **4. drome's services** | QEMU | The job log, store, gateway, proxy and runner as native services; drome's behaviour specs, area by area |
| **5. Real peripherals** | QEMU with KVM, devices passed through | Disks, network cards and a GPU driven by dromos' own drivers or handed to a guest |
| **6. The homelab** | Bare metal | dromos as the operating system of a homelab host, running a use case end to end |

## Open

Each is recorded as an issue in Gitea, as every open point and enhancement of dromos is.

- **Where lineage lives** (#1). How much of the stamp is the kernel's (identity, labels) and how
  much is a service's (the ordered log). The kernel must stay small enough to review.
- **The interface language** (#5). Its own, or an existing one (WIT, Cap'n Proto) restated.
- **Storage** (#6). drome's database and content-addressed store need a block driver and something
  that is durable beneath them.
- **Booting on hardware** (#7, #11). Stage 0 boots through QEMU's direct kernel loader (PVH). Bare metal
  needs UEFI: a boot loader of its own, or Limine.
- **The standard library** (#8). Whether dromos gets a Rust `std` target, which decides how much of
  drome's code moves and how much is rewritten.
- **Other processors** (#9). aarch64 is not planned; nothing should be written that closes it off.

## Not in this document

- **Specifications.** None exist yet. As in drome, no area is built before its specs are
  reviewed; stage 0 is the exception, as drome's walking skeleton was.
- **drome's own intent**, alternatives and use cases, which stay in drome's repository.
