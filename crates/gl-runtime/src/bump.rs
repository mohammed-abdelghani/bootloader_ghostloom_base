//! Bump allocator (docs/01-architecture.md): the first allocator, configured at runtime
//! once the memory map is up. Allocations before `init` fail (null) so
//! crates that touch `alloc` too early fail loudly instead of corrupting.

use core::alloc::{GlobalAlloc, Layout};
use core::sync::atomic::{AtomicU64, Ordering};

/// Global bump allocator; `init` sets the region (base must be aligned and
/// disjoint from payload/DTB/ghost).
pub struct GlobalBump {
    start: AtomicU64,
    next: AtomicU64,
    end: AtomicU64,
}

impl GlobalBump {
    pub const fn uninit() -> Self {
        Self {
            start: AtomicU64::new(0),
            next: AtomicU64::new(0),
            end: AtomicU64::new(0),
        }
    }

    /// Install the heap region. Later calls replace the region (fresh start).
    pub fn init(&self, base: u64, size: u64) {
        self.start.store(base, Ordering::Release);
        self.next.store(base, Ordering::Release);
        self.end.store(base.saturating_add(size), Ordering::Release);
    }

    /// Bytes still available.
    pub fn capacity(&self) -> u64 {
        self.end.load(Ordering::Acquire) - self.next.load(Ordering::Acquire)
    }
}

// SAFETY: alloc/dealloc uphold the GlobalAlloc contract — aligned,
// non-overlapping ranges inside the init()ed region; dealloc is a no-op
// bump (documented in docs/01-architecture.md).
unsafe impl GlobalAlloc for GlobalBump {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let mut cur = self.next.load(Ordering::Acquire);
        let end = self.end.load(Ordering::Acquire);
        if cur == 0 {
            return core::ptr::null_mut();
        }
        let aligned = (cur + layout.align() as u64 - 1) & !(layout.align() as u64 - 1);
        let next = aligned.wrapping_add(layout.size() as u64);
        if next > end || next < aligned {
            return core::ptr::null_mut();
        }
        // single core (AP-7); a CAS loop would be needed for SMP later
        self.next.store(next, Ordering::Release);
        cur = aligned;
        cur as *mut u8
    }

    unsafe fn dealloc(&self, _ptr: *mut u8, _layout: Layout) {
        // bump: no per-allocation free (docs/01-architecture.md)
    }
}
