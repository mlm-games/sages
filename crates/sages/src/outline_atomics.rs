use core::sync::atomic::{AtomicU16, AtomicU32, AtomicU64, AtomicU8, Ordering};

macro_rules! ldop {
    ($name:ident, $t:ty, $atomic:ident, $op:ident, $ord:expr) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn $name(val: $t, ptr: *mut $t) -> $t {
            unsafe { $atomic::from_ptr(ptr) }.$op(val, $ord)
        }
    };
}

macro_rules! cas {
    ($name:ident, $t:ty, $atomic:ident, $ord:expr, $fail:expr) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn $name(expected: $t, desired: $t, ptr: *mut $t) -> $t {
            let atomic = unsafe { $atomic::from_ptr(ptr) };
            let mut current = expected;
            loop {
                match atomic.compare_exchange_weak(current, desired, $ord, $fail) {
                    Ok(previous) => return previous,
                    Err(actual) => {
                        if actual != expected {
                            return actual;
                        }
                        current = actual;
                    }
                }
            }
        }
    };
}

ldop!(__aarch64_ldadd1_acq, u8, AtomicU8, fetch_add, Ordering::Acquire);
ldop!(__aarch64_ldadd1_acq_rel, u8, AtomicU8, fetch_add, Ordering::AcqRel);
ldop!(__aarch64_ldadd1_rel, u8, AtomicU8, fetch_add, Ordering::Release);
ldop!(__aarch64_ldadd1_relax, u8, AtomicU8, fetch_add, Ordering::Relaxed);
ldop!(__aarch64_ldadd2_acq, u16, AtomicU16, fetch_add, Ordering::Acquire);
ldop!(__aarch64_ldadd2_acq_rel, u16, AtomicU16, fetch_add, Ordering::AcqRel);
ldop!(__aarch64_ldadd2_rel, u16, AtomicU16, fetch_add, Ordering::Release);
ldop!(__aarch64_ldadd2_relax, u16, AtomicU16, fetch_add, Ordering::Relaxed);
ldop!(__aarch64_ldadd4_acq, u32, AtomicU32, fetch_add, Ordering::Acquire);
ldop!(__aarch64_ldadd4_acq_rel, u32, AtomicU32, fetch_add, Ordering::AcqRel);
ldop!(__aarch64_ldadd4_rel, u32, AtomicU32, fetch_add, Ordering::Release);
ldop!(__aarch64_ldadd4_relax, u32, AtomicU32, fetch_add, Ordering::Relaxed);
ldop!(__aarch64_ldadd8_acq, u64, AtomicU64, fetch_add, Ordering::Acquire);
ldop!(__aarch64_ldadd8_acq_rel, u64, AtomicU64, fetch_add, Ordering::AcqRel);
ldop!(__aarch64_ldadd8_rel, u64, AtomicU64, fetch_add, Ordering::Release);
ldop!(__aarch64_ldadd8_relax, u64, AtomicU64, fetch_add, Ordering::Relaxed);

ldop!(__aarch64_ldclr1_acq, u8, AtomicU8, fetch_and, Ordering::Acquire);
ldop!(__aarch64_ldclr1_acq_rel, u8, AtomicU8, fetch_and, Ordering::AcqRel);
ldop!(__aarch64_ldclr1_rel, u8, AtomicU8, fetch_and, Ordering::Release);
ldop!(__aarch64_ldclr1_relax, u8, AtomicU8, fetch_and, Ordering::Relaxed);
ldop!(__aarch64_ldclr2_acq, u16, AtomicU16, fetch_and, Ordering::Acquire);
ldop!(__aarch64_ldclr2_acq_rel, u16, AtomicU16, fetch_and, Ordering::AcqRel);
ldop!(__aarch64_ldclr2_rel, u16, AtomicU16, fetch_and, Ordering::Release);
ldop!(__aarch64_ldclr2_relax, u16, AtomicU16, fetch_and, Ordering::Relaxed);
ldop!(__aarch64_ldclr4_acq, u32, AtomicU32, fetch_and, Ordering::Acquire);
ldop!(__aarch64_ldclr4_acq_rel, u32, AtomicU32, fetch_and, Ordering::AcqRel);
ldop!(__aarch64_ldclr4_rel, u32, AtomicU32, fetch_and, Ordering::Release);
ldop!(__aarch64_ldclr4_relax, u32, AtomicU32, fetch_and, Ordering::Relaxed);
ldop!(__aarch64_ldclr8_acq, u64, AtomicU64, fetch_and, Ordering::Acquire);
ldop!(__aarch64_ldclr8_acq_rel, u64, AtomicU64, fetch_and, Ordering::AcqRel);
ldop!(__aarch64_ldclr8_rel, u64, AtomicU64, fetch_and, Ordering::Release);
ldop!(__aarch64_ldclr8_relax, u64, AtomicU64, fetch_and, Ordering::Relaxed);

ldop!(__aarch64_ldset1_acq, u8, AtomicU8, fetch_or, Ordering::Acquire);
ldop!(__aarch64_ldset1_acq_rel, u8, AtomicU8, fetch_or, Ordering::AcqRel);
ldop!(__aarch64_ldset1_rel, u8, AtomicU8, fetch_or, Ordering::Release);
ldop!(__aarch64_ldset1_relax, u8, AtomicU8, fetch_or, Ordering::Relaxed);
ldop!(__aarch64_ldset2_acq, u16, AtomicU16, fetch_or, Ordering::Acquire);
ldop!(__aarch64_ldset2_acq_rel, u16, AtomicU16, fetch_or, Ordering::AcqRel);
ldop!(__aarch64_ldset2_rel, u16, AtomicU16, fetch_or, Ordering::Release);
ldop!(__aarch64_ldset2_relax, u16, AtomicU16, fetch_or, Ordering::Relaxed);
ldop!(__aarch64_ldset4_acq, u32, AtomicU32, fetch_or, Ordering::Acquire);
ldop!(__aarch64_ldset4_acq_rel, u32, AtomicU32, fetch_or, Ordering::AcqRel);
ldop!(__aarch64_ldset4_rel, u32, AtomicU32, fetch_or, Ordering::Release);
ldop!(__aarch64_ldset4_relax, u32, AtomicU32, fetch_or, Ordering::Relaxed);
ldop!(__aarch64_ldset8_acq, u64, AtomicU64, fetch_or, Ordering::Acquire);
ldop!(__aarch64_ldset8_acq_rel, u64, AtomicU64, fetch_or, Ordering::AcqRel);
ldop!(__aarch64_ldset8_rel, u64, AtomicU64, fetch_or, Ordering::Release);
ldop!(__aarch64_ldset8_relax, u64, AtomicU64, fetch_or, Ordering::Relaxed);

ldop!(__aarch64_swp1_acq, u8, AtomicU8, swap, Ordering::Acquire);
ldop!(__aarch64_swp1_acq_rel, u8, AtomicU8, swap, Ordering::AcqRel);
ldop!(__aarch64_swp1_rel, u8, AtomicU8, swap, Ordering::Release);
ldop!(__aarch64_swp1_relax, u8, AtomicU8, swap, Ordering::Relaxed);
ldop!(__aarch64_swp2_acq, u16, AtomicU16, swap, Ordering::Acquire);
ldop!(__aarch64_swp2_acq_rel, u16, AtomicU16, swap, Ordering::AcqRel);
ldop!(__aarch64_swp2_rel, u16, AtomicU16, swap, Ordering::Release);
ldop!(__aarch64_swp2_relax, u16, AtomicU16, swap, Ordering::Relaxed);
ldop!(__aarch64_swp4_acq, u32, AtomicU32, swap, Ordering::Acquire);
ldop!(__aarch64_swp4_acq_rel, u32, AtomicU32, swap, Ordering::AcqRel);
ldop!(__aarch64_swp4_rel, u32, AtomicU32, swap, Ordering::Release);
ldop!(__aarch64_swp4_relax, u32, AtomicU32, swap, Ordering::Relaxed);
ldop!(__aarch64_swp8_acq, u64, AtomicU64, swap, Ordering::Acquire);
ldop!(__aarch64_swp8_acq_rel, u64, AtomicU64, swap, Ordering::AcqRel);
ldop!(__aarch64_swp8_rel, u64, AtomicU64, swap, Ordering::Release);
ldop!(__aarch64_swp8_relax, u64, AtomicU64, swap, Ordering::Relaxed);

cas!(__aarch64_cas1_acq, u8, AtomicU8, Ordering::Acquire, Ordering::Acquire);
cas!(__aarch64_cas1_acq_rel, u8, AtomicU8, Ordering::AcqRel, Ordering::Acquire);
cas!(__aarch64_cas1_rel, u8, AtomicU8, Ordering::Release, Ordering::Relaxed);
cas!(__aarch64_cas1_relax, u8, AtomicU8, Ordering::Relaxed, Ordering::Relaxed);
cas!(__aarch64_cas2_acq, u16, AtomicU16, Ordering::Acquire, Ordering::Acquire);
cas!(__aarch64_cas2_acq_rel, u16, AtomicU16, Ordering::AcqRel, Ordering::Acquire);
cas!(__aarch64_cas2_rel, u16, AtomicU16, Ordering::Release, Ordering::Relaxed);
cas!(__aarch64_cas2_relax, u16, AtomicU16, Ordering::Relaxed, Ordering::Relaxed);
cas!(__aarch64_cas4_acq, u32, AtomicU32, Ordering::Acquire, Ordering::Acquire);
cas!(__aarch64_cas4_acq_rel, u32, AtomicU32, Ordering::AcqRel, Ordering::Acquire);
cas!(__aarch64_cas4_rel, u32, AtomicU32, Ordering::Release, Ordering::Relaxed);
cas!(__aarch64_cas4_relax, u32, AtomicU32, Ordering::Relaxed, Ordering::Relaxed);
cas!(__aarch64_cas8_acq, u64, AtomicU64, Ordering::Acquire, Ordering::Acquire);
cas!(__aarch64_cas8_acq_rel, u64, AtomicU64, Ordering::AcqRel, Ordering::Acquire);
cas!(__aarch64_cas8_rel, u64, AtomicU64, Ordering::Release, Ordering::Relaxed);
cas!(__aarch64_cas8_relax, u64, AtomicU64, Ordering::Relaxed, Ordering::Relaxed);
