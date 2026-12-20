#[cfg(not(any(all(target_feature = "aes", target_feature = "neon"), docsrs)))] // docs.rs bypasses the target_feature check
compile_error!{"Gxhash requires aes and neon intrinsics. Make sure the processor supports it and build with RUSTFLAGS=\"-C target-cpu=native\" or RUSTFLAGS=\"-C target-feature=+aes,+neon\"."}

#[cfg(target_arch = "arm")]
use core::arch::arm::*;
#[cfg(target_arch = "aarch64")]
use core::arch::aarch64::*;

use super::*;

pub type State = int8x16_t;

#[inline(always)]
pub unsafe fn create_empty() -> State {
    vdupq_n_s8(0)
}

#[inline(always)]
pub unsafe fn create_seed(seed: i64) -> State {
    vreinterpretq_s8_s64(vdupq_n_s64(seed))
}

#[inline(always)]
pub unsafe fn seed_with_len(seed: State, len: usize) -> State {
    vreinterpretq_s8_u64(vsetq_lane_u64(len as u64, vreinterpretq_u64_s8(seed), 1))
}

#[inline(always)]
pub unsafe fn dup_u8(x: u8) -> State {
    vdupq_n_s8(x as i8)
}

#[inline(always)]
pub unsafe fn xor3(a: State, b: State, c: State) -> State {
    veorq_s8(veorq_s8(a, b), c)
}

#[inline(always)]
pub unsafe fn load_unaligned(p: *const State) -> State {
    vld1q_s8(p as *const i8)
}

#[inline(always)]
pub unsafe fn indices_vec() -> State {
    vreinterpretq_s8_u8(vld1q_u8([0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15].as_ptr()))
}

#[inline(always)]
pub unsafe fn get_partial_safe(data: *const State, len: usize) -> State {
    // Reading 16 bytes from data would cross a page boundary. Instead, we read the 16 bytes ending at
    // the end of the input: they belong to the page of the first and/or last byte of the input, so the
    // read is always valid. The table lookup then moves the input bytes to the front of the vector,
    // and indices beyond 15 pick the padding from the second table register.
    let end_vector: uint8x16_t;
    let start = (data as *const u8).add(len).sub(VECTOR_SIZE);
    core::arch::asm!("ldr {v:q}, [{start}]", start = in(reg) start, v = out(vreg) end_vector, options(nostack, preserves_flags, readonly));
    let indices = vreinterpretq_u8_s8(indices_vec());
    let shifted_indices = vaddq_u8(indices, vdupq_n_u8((VECTOR_SIZE - len) as u8));
    let table = uint8x16x2_t(end_vector, vdupq_n_u8(len as u8));
    vreinterpretq_s8_u8(vqtbl2q_u8(table, shifted_indices))
}

#[inline(always)]
pub unsafe fn get_partial_unsafe(data: *const State, len: usize) -> State {
    // May read out-of-bound, BUT we use inline assembly to ensure we can control the behavior
    // and prevent the compiler from doing any kind of optimization that might change the behavior.
    let oob_vector: State;
    core::arch::asm!("ldr {v:q}, [{data}]", data = in(reg) data, v = out(vreg) oob_vector, options(nostack, preserves_flags, readonly));
    let len_vec = vdupq_n_u8(len as u8);
    let mask = vcgtq_u8(len_vec, vreinterpretq_u8_s8(indices_vec()));
    // Input bytes, followed by padding bytes set to the input length
    vbslq_s8(mask, oob_vector, vreinterpretq_s8_u8(len_vec))
}

#[inline(always)]
// See https://blog.michaelbrase.com/2018/05/08/emulating-x86-aes-intrinsics-on-armv8-a
pub unsafe fn aes_encrypt(data: State, keys: State) -> State {
    // Encrypt
    let encrypted = vaeseq_u8(vreinterpretq_u8_s8(data), vdupq_n_u8(0));
    // Mix columns
    let mixed = vaesmcq_u8(encrypted);
    // Xor keys
    vreinterpretq_s8_u8(veorq_u8(mixed, vreinterpretq_u8_s8(keys)))
}

// Lane primitives: a chain lane_start, lane_absorb*, lane_end computes F(..F(F(key ^ b0) ^ b1).. ^ bn),
// F being an AES round without key (SubBytes, ShiftRows, MixColumns). On ARM, AESE xors its operands
// before SubBytes, so each block costs a single (fused) AESE + AESMC.
#[inline(always)]
pub unsafe fn lane_start(key: State, block: State) -> State {
    vreinterpretq_s8_u8(vaesmcq_u8(vaeseq_u8(vreinterpretq_u8_s8(key), vreinterpretq_u8_s8(block))))
}

#[inline(always)]
pub unsafe fn lane_absorb(mut lane: State, block: State) -> State {
    // Same as lane_start, but pins the result to the lane register. AESE xors its operands, so LLVM
    // may otherwise write the result in the block register, costing a move per block in loops.
    core::arch::asm!(
        "aese {lane:v}.16b, {block:v}.16b",
        "aesmc {lane:v}.16b, {lane:v}.16b",
        lane = inout(vreg) lane, block = in(vreg) block, options(pure, nomem, nostack, preserves_flags));
    lane
}

// Non-asm variant for straight-line (non-loop) code so LLVM's InlineCost stays tiny.
#[inline(always)]
pub unsafe fn lane_absorb_inline(lane: State, block: State) -> State {
    vreinterpretq_s8_u8(vaesmcq_u8(vaeseq_u8(vreinterpretq_u8_s8(lane), vreinterpretq_u8_s8(block))))
}

// Pure-intrinsic 2-round finalizer for GxHasher::finish, enabling LLVM to constant-fold KEYS across write_u* + finish.
#[cfg(feature = "std")]
#[inline(always)]
pub unsafe fn finalize_2_pure(hash: State, key: State) -> State {
    let h = vaesmcq_u8(vaeseq_u8(vreinterpretq_u8_s8(hash), vreinterpretq_u8_s8(key)));
    vreinterpretq_s8_u8(vaeseq_u8(h, vdupq_n_u8(0)))
}

// Fully pinned 2-round finalizer: Last(F(hash ^ k1) ^ k2).
// Bit-for-bit identical to x86 `_mm_aesenclast_si128(_mm_aesenc_si128(hash ^ k1, k2), 0)`.
#[inline(always)]
pub unsafe fn finalize_2_keys(mut hash: State, k1: State, k2: State) -> State {
    core::arch::asm!(
        "aese {h:v}.16b, {k1:v}.16b",
        "aesmc {h:v}.16b, {h:v}.16b",
        "aese {h:v}.16b, {k2:v}.16b",
        h = inout(vreg) hash,
        k1 = in(vreg) k1,
        k2 = in(vreg) k2,
        options(pure, nomem, nostack, preserves_flags)
    );
    hash
}

// Fully pinned 2-round finalizer for zero k2 (Last(F(hash ^ key))).
#[inline(always)]
pub unsafe fn finalize_2_pinned(hash: State, key: State) -> State {
    finalize_2_keys(hash, key, create_empty())
}

// Single Last round: Last(hash) with zero key.
#[inline(always)]
pub unsafe fn aes_last_zero(hash: State) -> State {
    vreinterpretq_s8_u8(vaeseq_u8(vreinterpretq_u8_s8(hash), vdupq_n_u8(0)))
}

#[inline(always)]
pub unsafe fn lane_end(lane: State) -> State {
    lane
}

#[cfg(feature = "std")]
#[inline(always)]
pub unsafe fn xor(a: State, b: State) -> State {
    veorq_s8(a, b)
}

#[cfg(feature = "std")]
#[inline(always)]
pub unsafe fn load_len(len: usize) -> State {
    load_u64(len as u64)
}

#[inline(always)]
pub unsafe fn ld(array: *const u32) -> State {
    vreinterpretq_s8_u32(vld1q_u32(array))
}

// Values are loaded in the lowest bits of the vector, the rest being zeroes.
#[cfg(feature = "std")]
#[inline(always)]
pub unsafe fn load_u8(x: u8) -> State {
    load_u64(x as u64)
}

#[cfg(feature = "std")]
#[inline(always)]
pub unsafe fn load_u16(x: u16) -> State {
    load_u64(x as u64)
}

#[cfg(feature = "std")]
#[inline(always)]
pub unsafe fn load_u32(x: u32) -> State {
    load_u64(x as u64)
}

#[cfg(feature = "std")]
#[inline(always)]
pub unsafe fn load_u64(x: u64) -> State {
    // fmov zeroes the upper half of the vector. LLVM otherwise emits a movi + mov pair for this.
    let v: State;
    core::arch::asm!("fmov {v:d}, {x}", v = out(vreg) v, x = in(reg) x, options(pure, nomem, nostack, preserves_flags));
    v
}

#[cfg(feature = "std")]
#[inline(always)]
pub unsafe fn load_u128(x: u128) -> State {
    let ptr = &x as *const u128 as *const i8;
    vld1q_s8(ptr)
}

#[cfg(feature = "std")]
#[inline(always)]
pub unsafe fn load_i8(x: i8) -> State {
    load_u8(x as u8)
}

#[cfg(feature = "std")]
#[inline(always)]
pub unsafe fn load_i16(x: i16) -> State {
    load_u16(x as u16)
}

#[cfg(feature = "std")]
#[inline(always)]
pub unsafe fn load_i32(x: i32) -> State {
    load_u32(x as u32)
}

#[cfg(feature = "std")]
#[inline(always)]
pub unsafe fn load_i64(x: i64) -> State {
    load_u64(x as u64)
}

#[cfg(feature = "std")]
#[inline(always)]
pub unsafe fn load_i128(x: i128) -> State {
    load_u128(x as u128)
}
