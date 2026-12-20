#[cfg(not(any(all(target_feature = "aes", target_feature = "sse2"), docsrs, doc)))] // docs.rs bypasses the target_feature check
compile_error!{"Gxhash requires aes and sse2 intrinsics. Make sure the processor supports it and build with RUSTFLAGS=\"-C target-cpu=native\" or RUSTFLAGS=\"-C target-feature=+aes,+sse2\"."}

#[cfg(all(feature = "hybrid", not(any(all(target_feature = "vaes", target_feature = "avx2"), docsrs, doc))))]
compile_error!{"Hybrid feature requires an x86 processor with vaes and avx2 intrinsics (e.g. RUSTFLAGS=\"-C target-cpu=native\" or \"-C target-feature=+vaes,+avx2\")."}

#[cfg(target_arch = "x86")]
use core::arch::x86::*;
#[cfg(target_arch = "x86_64")]
use core::arch::x86_64::*;

use super::*;

pub type State = __m128i;

#[inline(always)]
pub unsafe fn create_empty() -> State {
    _mm_setzero_si128()
}

#[inline(always)]
pub unsafe fn create_seed(seed: i64) -> State {
    _mm_set1_epi64x(seed)
}

#[inline(always)]
pub unsafe fn seed_with_len(seed: State, len: usize) -> State {
    _mm_unpacklo_epi64(seed, load_u64(len as u64))
}

#[inline(always)]
pub unsafe fn dup_u8(x: u8) -> State {
    _mm_set1_epi8(x as i8)
}

#[inline(always)]
pub unsafe fn xor3(a: State, b: State, c: State) -> State {
    _mm_xor_si128(_mm_xor_si128(a, b), c)
}

#[inline(always)]
pub unsafe fn load_unaligned(p: *const State) -> State {
    _mm_loadu_si128(p)
}

#[inline(always)]
unsafe fn load_unaligned_asm(p: *const u8) -> State {
    let v: State;
    #[cfg(target_feature = "avx")]
    core::arch::asm!("vmovdqu {0}, [{1}]", out(xmm_reg) v, in(reg) p, options(nostack, preserves_flags, readonly));
    #[cfg(not(target_feature = "avx"))]
    core::arch::asm!("movdqu {0}, [{1}]", out(xmm_reg) v, in(reg) p, options(nostack, preserves_flags, readonly));
    v
}

// Reading 16 bytes from data would cross a page boundary. Instead, we read the 16 bytes ending at the end of
// the input: they belong to the page of the first and/or last byte of the input, so the read is always valid.
// The input bytes are then moved to the front of the vector, followed by padding bytes set to the input length.
#[inline(always)]
unsafe fn load_end(data: *const State, len: usize) -> State {
    let start = (data as *const u8).add(len).sub(VECTOR_SIZE);
    load_unaligned_asm(start)
}

#[cfg(target_feature = "ssse3")]
#[inline(always)]
pub unsafe fn get_partial_safe(data: *const State, len: usize) -> State {
    let indices = _mm_set_epi8(15, 14, 13, 12, 11, 10, 9, 8, 7, 6, 5, 4, 3, 2, 1, 0);
    let shifted = _mm_shuffle_epi8(load_end(data, len), _mm_add_epi8(indices, _mm_set1_epi8((VECTOR_SIZE - len) as i8)));
    let len_vec = _mm_set1_epi8(len as i8);
    let mask = _mm_cmpgt_epi8(len_vec, indices);
    _mm_xor_si128(_mm_and_si128(_mm_xor_si128(shifted, len_vec), mask), len_vec)
}

#[cfg(not(target_feature = "ssse3"))]
#[cold]
#[inline(never)]
pub unsafe fn get_partial_safe(data: *const State, len: usize) -> State {
    let mut buffer = [len as u8; VECTOR_SIZE * 2];
    _mm_storeu_si128(buffer.as_mut_ptr() as *mut State, load_end(data, len));
    _mm_loadu_si128(buffer.as_ptr().add(VECTOR_SIZE - len) as *const State)
}

#[inline(always)]
pub unsafe fn get_partial_unsafe(data: *const State, len: usize) -> State {
    // May read past the end of the slice within the same 4KiB page; inline assembly prevents
    // the compiler from optimizing based on slice bounds.
    let oob_vector = load_unaligned_asm(data as *const u8);
    let indices = _mm_set_epi8(15, 14, 13, 12, 11, 10, 9, 8, 7, 6, 5, 4, 3, 2, 1, 0);
    let len_vec = _mm_set1_epi8(len as i8);
    let mask = _mm_cmpgt_epi8(len_vec, indices);
    // Input bytes, followed by padding bytes set to the input length
    _mm_xor_si128(_mm_and_si128(_mm_xor_si128(oob_vector, len_vec), mask), len_vec)
}

#[inline(always)]
#[allow(dead_code)]
pub unsafe fn aes_encrypt(data: State, keys: State) -> State {
    _mm_aesenc_si128(data, keys)
}

#[inline(always)]
#[allow(dead_code)]
pub unsafe fn aes_encrypt_last(data: State, keys: State) -> State {
    _mm_aesenclast_si128(data, keys)
}

#[inline(always)]
#[allow(dead_code)]
pub unsafe fn ld(array: *const u32) -> State {
    _mm_loadu_si128(array as *const State)
}

// Lane primitives: a chain lane_start, lane_absorb*, lane_end computes F(..F(F(key ^ b0) ^ b1).. ^ bn),
// F being an AES round without key (SubBytes, ShiftRows, MixColumns). AESENC xors its key after
// MixColumns, so the lane holds the value to encrypt, already xored with the last absorbed block:
// each block costs a single AESENC, plus one at the end of the chain.
#[inline(always)]
pub unsafe fn lane_start(key: State, block: State) -> State {
    _mm_xor_si128(key, block)
}

#[inline(always)]
pub unsafe fn lane_absorb(lane: State, block: State) -> State {
    _mm_aesenc_si128(lane, block)
}

#[inline(always)]
pub unsafe fn lane_absorb_inline(lane: State, block: State) -> State {
    _mm_aesenc_si128(lane, block)
}

#[inline(always)]
pub unsafe fn lane_end(lane: State) -> State {
    _mm_aesenc_si128(lane, _mm_setzero_si128())
}

// Fused lane_end + 2-round finalizer: Last(F(F(lane) ^ k1) ^ k2), bit-for-bit identical to ARM64.
// Fuses lane_end's AESENC with k1 to avoid a redundant vpxor on the critical path.
#[inline(always)]
pub unsafe fn finalize_lane_2_keys(lane: State, k1: State, k2: State) -> State {
    _mm_aesenclast_si128(_mm_aesenc_si128(_mm_aesenc_si128(lane, k1), k2), _mm_setzero_si128())
}

// 2-round finalizer: Last(F(hash ^ key))
#[cfg(feature = "std")]
#[inline(always)]
pub unsafe fn finalize_2_pure(hash: State, key: State) -> State {
    _mm_aesenclast_si128(_mm_aesenc_si128(_mm_xor_si128(hash, key), _mm_setzero_si128()), _mm_setzero_si128())
}

#[inline(always)]
pub unsafe fn aes_last_zero(hash: State) -> State {
    _mm_aesenclast_si128(hash, _mm_setzero_si128())
}

#[inline(always)]
pub unsafe fn xor(a: State, b: State) -> State {
    _mm_xor_si128(a, b)
}

#[cfg(feature = "std")]
#[inline(always)]
pub unsafe fn load_len(len: usize) -> State {
    load_u64(len as u64)
}

// 256-bit VAES variants of compress_lanes_4, compress_lanes_8, and compress_16:
// each 256-bit instruction processes two consecutive 128-bit lanes with bit-for-bit identical output.
#[cfg(feature = "hybrid")]
#[inline(always)]
pub unsafe fn compress_lanes_4(ptr: *const State, len: usize, seed: State) -> State {
    let ptr = ptr as *const __m256i;
    let last = ptr.cast::<u8>().add(len - 4 * VECTOR_SIZE).cast::<__m256i>();
    let seed = _mm256_set_m128i(seed, seed);
    let mut l0 = _mm256_xor_si256(seed, _mm256_loadu_si256(ptr));
    let mut l1 = _mm256_xor_si256(seed, _mm256_loadu_si256(ptr.add(1)));
    let mut ptr = ptr.add(2);
    while ptr < last {
        l0 = _mm256_aesenc_epi128(l0, _mm256_loadu_si256(ptr));
        l1 = _mm256_aesenc_epi128(l1, _mm256_loadu_si256(ptr.add(1)));
        ptr = ptr.add(2);
    }
    let zero = _mm256_setzero_si256();
    l0 = _mm256_aesenc_epi128(_mm256_aesenc_epi128(l0, _mm256_loadu_si256(last)), zero);
    l1 = _mm256_aesenc_epi128(_mm256_aesenc_epi128(l1, _mm256_loadu_si256(last.add(1))), zero);
    let m0 = _mm256_castsi256_si128(l0);
    let m1 = _mm256_extracti128_si256(l0, 1);
    let m2 = _mm256_castsi256_si128(l1);
    let m3 = _mm256_extracti128_si256(l1, 1);
    crate::gxhash::merge_4_chain([m0, m1, m2, m3])
}

#[cfg(feature = "hybrid")]
#[inline(always)]
pub unsafe fn compress_lanes_8(ptr: *const State, len: usize, seed: State) -> State {
    let ptr = ptr as *const __m256i;
    let last = ptr.cast::<u8>().add(len - 8 * VECTOR_SIZE).cast::<__m256i>();
    let seed = _mm256_set_m128i(seed, seed);
    let mut lanes = [seed; 4];
    for i in 0..4 {
        lanes[i] = _mm256_xor_si256(seed, _mm256_loadu_si256(ptr.add(i)));
    }
    let mut ptr = ptr.add(4);
    if len > 3 * 8 * VECTOR_SIZE {
        let last2 = last.sub(4);
        while ptr < last2 {
            for i in 0..4 {
                lanes[i] = _mm256_aesenc_epi128(lanes[i], _mm256_loadu_si256(ptr.add(i)));
            }
            for i in 0..4 {
                lanes[i] = _mm256_aesenc_epi128(lanes[i], _mm256_loadu_si256(ptr.add(4 + i)));
            }
            ptr = ptr.add(8);
        }
    }
    while ptr < last {
        for i in 0..4 {
            lanes[i] = _mm256_aesenc_epi128(lanes[i], _mm256_loadu_si256(ptr.add(i)));
        }
        ptr = ptr.add(4);
    }
    let zero = _mm256_setzero_si256();
    for i in 0..4 {
        lanes[i] = _mm256_aesenc_epi128(_mm256_aesenc_epi128(lanes[i], _mm256_loadu_si256(last.add(i))), zero);
    }
    // Same merge as merge_8_fused: lane i with lane i + 4, then 4-lane chain.
    lanes[0] = _mm256_aesenc_epi128(lanes[0], lanes[2]);
    lanes[1] = _mm256_aesenc_epi128(lanes[1], lanes[3]);
    let m0 = _mm256_castsi256_si128(lanes[0]);
    let m1 = _mm256_extracti128_si256(lanes[0], 1);
    let m2 = _mm256_castsi256_si128(lanes[1]);
    let m3 = _mm256_extracti128_si256(lanes[1], 1);
    crate::gxhash::merge_4_chain([m0, m1, m2, m3])
}

// Same as the generic compress_16, but each 256-bit instruction processes two consecutive lanes.
#[cfg(feature = "hybrid")]
#[allow(improper_ctypes_definitions)]
#[inline(never)]
pub unsafe extern "C" fn compress_16<const GXHASH: bool>(ptr: *const State, len: usize, seed: State) -> State {
    let ptr = ptr as *const __m256i;
    let last = ptr.cast::<u8>().add(len - 16 * VECTOR_SIZE).cast::<__m256i>();
    let seed = _mm256_set_m128i(seed, seed);
    let mut lanes = [seed; 8];
    for i in 0..8 {
        lanes[i] = _mm256_xor_si256(seed, _mm256_loadu_si256(ptr.add(i)));
    }
    let mut ptr = ptr.add(8);
    while ptr < last {
        for i in 0..8 {
            lanes[i] = _mm256_aesenc_epi128(lanes[i], _mm256_loadu_si256(ptr.add(i)));
        }
        ptr = ptr.add(8);
    }
    let zero = _mm256_setzero_si256();
    for i in 0..8 {
        lanes[i] = _mm256_aesenc_epi128(_mm256_aesenc_epi128(lanes[i], _mm256_loadu_si256(last.add(i))), zero);
    }
    // Same merge as merge_16_fused: lane i with lane i + 8, then i with i + 4, then 4-lane chain.
    for i in 0..4 {
        lanes[i] = _mm256_aesenc_epi128(lanes[i], lanes[i + 4]);
    }
    for i in 0..2 {
        lanes[i] = _mm256_aesenc_epi128(lanes[i], lanes[i + 2]);
    }
    let m0 = _mm256_castsi256_si128(lanes[0]);
    let m1 = _mm256_extracti128_si256(lanes[0], 1);
    let m2 = _mm256_castsi256_si128(lanes[1]);
    let m3 = _mm256_extracti128_si256(lanes[1], 1);
    let hash = crate::gxhash::merge_4_chain([m0, m1, m2, m3]);
    if GXHASH { aes_last_zero(hash) } else { hash }
}

// Values are loaded in the lowest bits of the vector, the rest being zeroes.
#[cfg(feature = "std")]
#[inline(always)]
pub unsafe fn load_u8(x: u8) -> State {
    _mm_cvtsi32_si128(x as i32)
}

#[cfg(feature = "std")]
#[inline(always)]
pub unsafe fn load_u16(x: u16) -> State {
    _mm_cvtsi32_si128(x as i32)
}

#[cfg(feature = "std")]
#[inline(always)]
pub unsafe fn load_u32(x: u32) -> State {
    _mm_cvtsi32_si128(x as i32)
}

#[inline(always)]
pub unsafe fn load_u64(x: u64) -> State {
    _mm_set_epi64x(0, x as i64)
}

#[cfg(feature = "std")]
#[inline(always)]
pub unsafe fn load_u128(x: u128) -> State {
    let ptr = &x as *const u128 as *const State;
    _mm_loadu_si128(ptr)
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
