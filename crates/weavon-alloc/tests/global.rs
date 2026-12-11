//! The allocator as the global allocator of a program.

#![allow(
    clippy::unwrap_used,
    reason = "a failed step stops the test with a panic"
)]

use std::num::NonZeroUsize;

use weavon_alloc::CountingAllocator;

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator::new();

const MIB: usize = 1 << 20;

#[test]
fn a_vector_above_the_ceiling_is_refused_and_one_below_it_is_not() {
    let mut before = Vec::<u8>::new();
    assert!(before.try_reserve_exact(64 * MIB).is_ok());
    assert_eq!(ALLOCATOR.live(), 0);
    drop(before);
    ALLOCATOR.limit(NonZeroUsize::new(32 * MIB).unwrap());
    let mut above = Vec::<u8>::new();
    assert!(above.try_reserve_exact(64 * MIB).is_err());
    let mut below = Vec::<u8>::new();
    assert!(below.try_reserve_exact(16 * MIB).is_ok());
    assert!(ALLOCATOR.live() >= 16 * MIB);
    drop(below);
    assert!(ALLOCATOR.live() < MIB);
}
