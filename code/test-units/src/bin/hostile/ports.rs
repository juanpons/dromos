//! BS-55: every I/O port faults.
//!
//! "A child of a, made for each": a fault stops the unit, so each access has a unit of its
//! own: for each port from 0 to 65,535, twelve units: one that reads and one that writes in
//! each width of one, two and four bytes, by the plain instruction (`in`, `out`) and by the
//! one for a string (`ins`, `outs`). 786,432 units. Each is made from an image `t` writes by
//! hand, the port and the access set in its code, and is passed nothing: "a holds no
//! capability". Its code is the access and then `exit`: a unit whose access did not fault ends
//! and sends no fault message.
//!
//! `t` receives each fault message itself, on the endpoint it named, and looks at it: the
//! unit, the kind `instruction`, and the address of the access. So that `t` is not left
//! waiting should an access not fault, a unit knocks on the endpoint twice a second; `t` then
//! reads what became of the child.
//!
//! Between the two lines `t` writes around the children it writes nothing: what the serial
//! port carries there, the host judges (test/features/steps/hostile.py).

use dromos_test_units::{KNOCK, Outcome, T, facts_of, fail, need, receive_numbers, reply_numbers};
use unit::abi::{NO_HANDLE, PAGE, fault, state};
use unit::{drop_capability, end, println};

use crate::images::{self, ACCESSES, ACCESS_AT, TEXT};
use crate::{Make, make, state_name, watched};

/// How many ports there are. Fixed by the scenario.
const PORTS: u32 = 65_536;
/// How many knocks `t` takes, with the child still running, before it gives the child up.
const KNOCKS: u64 = 4;

pub(crate) fn bs_55(t: &mut T) -> Outcome {
    let image = images::image(t, 4 * PAGE, &images::port_code(0, 0))?;
    let quota = images::least_quota(image.handle)?;
    let endpoint = t.endpoint()?;
    let knocker = watched(t, endpoint, 500)?;
    println!("hostile: BS-55 {PORTS} ports, {} units for each, with a quota of {quota} bytes and no capability", ACCESSES.len());
    println!("hostile: BS-55 children begin");
    let mut faulted = 0u64;
    for port in 0..PORTS {
        for (access, (does, _)) in ACCESSES.iter().enumerate() {
            image.put_code(&images::port_code(port as u16, access));
            let child = match make(&Make { image: image.handle, fault: endpoint, ..Make::plain(quota, 20) }, &[]) {
                Ok(child) => child,
                Err(refusal) => fail!("create-unit for the child that {does} port {port} was refused {}", refusal.name()),
            };
            let outcome = (|| {
                let mut knocks = 0;
                loop {
                    let mut numbers = [0u64; 4];
                    let received = need!("t's receive on the fault endpoint", receive_numbers(endpoint, &mut numbers, &mut []));
                    if received.reply != NO_HANDLE {
                        let _ = reply_numbers(received.reply, &[]);
                        if received.stamp.unit != knocker || numbers[0] != KNOCK {
                            fail!("a call of unit {} arrived on the fault endpoint", received.stamp.unit);
                        }
                        // A knock may have been waiting before the fault message was: a child
                        // that t reads as faulted has its message next.
                        knocks += 1;
                        let became = state_name(child);
                        if became == "ended" || knocks >= KNOCKS {
                            fail!("the child that {does} port {port} did not fault: no fault message came, and t reads it as {became}");
                        }
                        continue;
                    }
                    let facts = need!("t's read-unit on a child that faulted", facts_of(child));
                    if received.length != 24 || received.capability_count != 0 || numbers[0] != facts.id || received.stamp.unit != facts.id {
                        fail!(
                            "the fault message of the child that {does} port {port}, unit {}, has {} bytes, names unit {} and its stamp unit {}",
                            facts.id,
                            received.length,
                            numbers[0],
                            received.stamp.unit
                        );
                    }
                    if numbers[1] != fault::INSTRUCTION || numbers[2] != TEXT + ACCESS_AT {
                        fail!(
                            "the child that {does} port {port} faulted with the kind {} at {:#x}, not instruction at {:#x}",
                            dromos_test_units::kind_name(numbers[1]),
                            numbers[2],
                            TEXT + ACCESS_AT
                        );
                    }
                    if facts.state != state::FAULTED {
                        fail!("after its fault message t reads the child that {does} port {port} in state {}, not faulted", facts.state);
                    }
                    return Ok(());
                }
            })();
            let ended = end(child);
            let _ = drop_capability(child);
            outcome?;
            if let Err(refusal) = ended {
                fail!("t's end of the child that {does} port {port} was refused {}", refusal.name());
            }
            faulted += 1;
        }
    }
    println!("hostile: BS-55 children ended");
    println!("hostile: BS-55 {faulted} children faulted, each with the kind instruction at its access");
    Ok(())
}
