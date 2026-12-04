//! Panic handler: record the panic in the Black Box (docs/02-components.md —
//! survives warm reset where dram_retention holds), then halt safely.
//! The panic path never allocates — the heap itself may be what failed.

use crate::blackbox;
use gl_diag::Stage;
use gl_hal::Console as _;

/// Adapter: `core::fmt::Write` over a heap byte vector (S2+ logging only —
/// never in the panic path).
pub struct FmtWriter<'a>(pub &'a mut alloc::vec::Vec<u8>);

impl core::fmt::Write for FmtWriter<'_> {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        self.0.extend_from_slice(s.as_bytes());
        Ok(())
    }
}

/// Record the panic (Black Box) and halt — called by the binary's
/// `#[panic_handler]` (target-gated there; the lib stays host-checkable).
/// Record the panic (Black Box) and halt — called by the binary's
/// `#[panic_handler]` (target-gated there; the lib stays host-checkable).
pub fn report_and_halt(info: &core::panic::PanicInfo<'_>) -> ! {
    // Fixed-buffer writer: no allocation on the panic path.
    let mut w = Fixed {
        buf: [0; 192],
        used: 0,
    };
    {
        use core::fmt::Write as _;
        let _ = core::write!(w, "PANIC: {info}");
    }
    let text = core::str::from_utf8(&w.buf[..w.used]).unwrap_or("PANIC: <unprintable>");

    // Console echo (docs/01-architecture.md: the internal log goes to the console AND the
    // Black Box): best-effort and allocation-free — the Null console absorbs
    // it when the early console is not registered yet. Without this, a panic
    // before the console exists is completely silent on the wire (measured:
    // the bench's DTB parse panic printed nothing until this echo).
    {
        let mut console = crate::arch::early_console();
        console.write(text.as_bytes());
        console.write(b"\r\n");
    }

    // Black Box record — the durable reason a warm reset happened (docs/02-components.md).
    // Console rendering of the Black Box happens on the next boot (S2), which
    // keeps this path allocation-free.
    if let Some(bb) = blackbox() {
        let _ = bb.push(0, Stage::Unknown, gl_diag::LogLevel::Error, text);
    }

    crate::handoff::safe_halt();
}

/// Fixed-capacity writer used by the panic path (module-level impl — local
/// impl blocks misbehave in this toolchain).
struct Fixed {
    buf: [u8; 192],
    used: usize,
}

impl core::fmt::Write for Fixed {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        let space = self.buf.len() - self.used;
        let n = s.len().min(space);
        self.buf[self.used..self.used + n].copy_from_slice(&s.as_bytes()[..n]);
        self.used += n;
        Ok(())
    }
}
