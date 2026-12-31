//! Runs one instruction after the other with many states of all registers, and says what came of it. What to
//! run stands at 0x1_0000, put there by the example `against` of `ecad-mcu`. It only uses what every Cortex-M4
//! has, so QEMU and we can run the same bytes.
//!
//! Build: `cargo build --release`, then `arm-none-eabi-objcopy -O binary target/*/release/against ../../m4.bin`.

#![no_std]
#![no_main]

use core::arch::{asm, global_asm};
use core::ptr::{read_volatile, write_volatile};

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {}
}

unsafe extern "C" {
    fn run(state: *const u32, place: u32, out: *mut u32);
}

/// How it was entered, and what is said about each instruction.
#[repr(C)]
struct Plan {
    /// A serial port to talk over, and what gives it its clock. Without one it talks to a debugger.
    port: u32,
    clock: u32,
    clock_bits: u32,
    /// All registers after each run, and not only their sum.
    tells_all: u32,
    ops: u32,
    states: u32,
}

const PLAN: *const Plan = 0x1_0000 as *const Plan;
/// Registers 0 to 12 and 14, the flags, the status of the unit, and its registers.
const STATE: usize = 48;
const ROOM: usize = 64;
const OUT: *mut u32 = 0x2000_0000 as *mut u32;
pub const MEMORY: *mut u32 = 0x2000_0400 as *mut u32;

global_asm!(
    ".syntax unified",
    ".section .vectors, \"a\"",
    ".word start",
    ".rept 14",
    ".word failed",
    ".endr",
    ".text",
    ".thumb_func",
    "start: bl main",
    // Which of them went wrong stands on the stack.
    ".thumb_func",
    "failed: ldr r0, [sp, #24]",
    "bl wrong",
    ".thumb_func",
    ".global run",
    "run: push {{r4-r11, lr}}",
    "push {{r2-r5}}",
    "adr r3, 1f",
    "adds r3, #1",
    "str r3, [sp, #8]",
    "str r1, [sp, #4]",
    "ldr r3, [r0, #60]",
    "vmsr fpscr, r3",
    "add r3, r0, #64",
    "vldmia r3, {{s0-s31}}",
    "ldr r3, [r0, #56]",
    "msr apsr_nzcvqg, r3",
    "ldr lr, [r0, #52]",
    "ldmia.w r0, {{r0-r12}}",
    "ldr.w pc, [sp, #4]",
    ".balign 4",
    "1: str r0, [sp, #12]",
    "ldr r0, [sp]",
    "add.w r0, r0, #4",
    "stmia.w r0, {{r1-r12, lr}}",
    "sub.w r0, r0, #4",
    "ldr r1, [sp, #12]",
    "str r1, [r0]",
    "mrs r1, apsr",
    "str r1, [r0, #56]",
    "vmrs r1, fpscr",
    "str r1, [r0, #60]",
    "add.w r0, r0, #64",
    "vstmia r0, {{s0-s31}}",
    "pop {{r2-r5}}",
    "pop {{r4-r11, pc}}",
);

fn ask(what: u32, with: u32) {
    unsafe { asm!("bkpt 0xAB", inout("r0") what => _, in("r1") with) };
}

fn say(text: &[u8; 10]) {
    let port = unsafe { (*PLAN).port };
    if port == 0 {
        return ask(4, text.as_ptr() as u32);
    }
    for b in &text[..9] {
        unsafe {
            while read_volatile(port as *const u32) & 0x80 == 0 {
                core::hint::spin_loop();
            }
            write_volatile((port + 4) as *mut u32, u32::from(*b));
        }
    }
}

fn number(value: u32, end: u8) {
    let mut text = [0; 10];
    for (k, t) in text[..8].iter_mut().enumerate() {
        let four = (value >> (28 - 4 * k) & 15) as u8;
        *t = if four < 10 { b'0' + four } else { b'a' + four - 10 };
    }
    text[8] = end;
    say(&text);
}

#[unsafe(no_mangle)]
extern "C" fn wrong(at: u32) -> ! {
    number(at, b'!');
    end()
}

fn end() -> ! {
    number(0, b'.');
    if unsafe { (*PLAN).port } == 0 {
        ask(0x18, 0x2_0026);
    }
    loop {
        unsafe { asm!("wfi") };
    }
}

#[unsafe(no_mangle)]
extern "C" fn main() -> ! {
    unsafe {
        write_volatile(0xE000_ED88 as *mut u32, 0xF0_0000);
        asm!("dsb", "isb");
        let plan = &*PLAN;
        if plan.port != 0 {
            let clock = plan.clock as *mut u32;
            write_volatile(clock, read_volatile(clock) | plan.clock_bits);
            write_volatile((plan.port + 8) as *mut u32, 16);
            write_volatile((plan.port + 12) as *mut u32, 0x2008);
        }
        // Each has three words, with the first bit for those that touch memory.
        let ops = PLAN.add(1).cast::<u32>();
        let states = ops.add(plan.ops as usize * 4);
        for k in 0..plan.ops as usize {
            let op = ops.add(k * 4);
            let touches = *op.add(3) != 0;
            let mut sum = 0u32;
            for j in 0..plan.states as usize {
                let half = if touches { plan.states as usize } else { 0 };
                let state = states.add((j + half) * STATE);
                if touches {
                    (0..ROOM).for_each(|k| *MEMORY.add(k) = *state.add(k % STATE) ^ k as u32);
                }
                run(state, op as u32 | 1, OUT);
                let mut add = |from: *const u32, count: usize| {
                    for k in 0..count {
                        let value = read_volatile(from.add(k));
                        sum = (sum.rotate_left(5) ^ value).wrapping_mul(0x9E37_79B1);
                        if plan.tells_all != 0 {
                            number(value, b' ');
                        }
                    }
                };
                add(OUT, STATE);
                if touches {
                    add(MEMORY, ROOM);
                }
            }
            number(sum, b'\n');
        }
    }
    end()
}
