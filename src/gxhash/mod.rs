pub(crate) mod platform;

use platform::*;

/// Hashes an arbitrary stream of bytes to an u32.
///
/// # Example
///
/// ```
/// let bytes = [42u8; 1000];
/// let seed = 1234;
/// println!("Hash is {:x}!", gxhash::gxhash32(&bytes, seed));
/// ```
#[inline(always)]
pub fn gxhash32(input: &[u8], seed: i64) -> u32 {
    unsafe {
        let p = &gxhash_raw(input, create_seed(seed)) as *const State as *const u32;
        *p
    }
}

/// Hashes an arbitrary stream of bytes to an u64.
///
/// # Example
///
/// ```
/// let bytes = [42u8; 1000];
/// let seed = 1234;
/// println!("Hash is {:x}!", gxhash::gxhash64(&bytes, seed));
/// ```
#[inline(always)]
pub fn gxhash64(input: &[u8], seed: i64) -> u64 {
    unsafe {
        let p = &gxhash_raw(input, create_seed(seed)) as *const State as *const u64;
        *p
    }
}

/// Hashes an arbitrary stream of bytes to an u128.
///
/// # Example
///
/// ```
/// let bytes = [42u8; 1000];
/// let seed = 1234;
/// println!("Hash is {:x}!", gxhash::gxhash128(&bytes, seed));
/// ```
#[inline(always)]
pub fn gxhash128(input: &[u8], seed: i64) -> u128 {
    unsafe {
        let p = &gxhash_raw(input, create_seed(seed)) as *const State as *const u128;
        *p
    }
}

#[inline(always)]
pub(crate) unsafe fn gxhash_raw(input: &[u8], seed: State) -> State {
    let len = input.len();
    let ptr = input.as_ptr() as *const State;

    if len <= VECTOR_SIZE {
        let block = if len != 0 {
            get_partial(ptr, len)
        } else {
            cold_path();
            create_empty()
        };
        let lane = lane_start(seed, block);
        // Pass `dup_u8(len)` directly into Round 3's free AESE/AESENC key slot:
        // Last(F(F(seed ^ block) ^ KEYS[0]) ^ dup_u8(len)) separates all lengths 0..=16 with ZERO extra eor/vpxor!
        return finalize_lane_2_keys(lane, ld(KEYS.as_ptr()), dup_u8(len as u8));
    }

    if len <= VECTOR_SIZE * 8 {
        // Broadcast len (17..=128) across all 16 bytes and mix with seed & KEYS[0] (0 AES rounds).
        // Non-symmetric KEYS[0] is also injected after AES Round 1 (in finalization for 17..=64B
        // and in the merge for 65..=128B) so KEYS[0] cannot be cancelled for 64-bit half-swap symmetry.
        let len_vec = dup_u8(len as u8);
        let keys0 = ld(KEYS.as_ptr());
        let seed_len = xor3(seed, len_vec, keys0);
        if len <= VECTOR_SIZE * 4 {
            let end = ptr.cast::<u8>().add(len).cast::<State>();
            let mut a = lane_start(seed_len, load_unaligned(ptr));
            a = absorb_after_two_rounds(a, load_unaligned(end.sub(1)), len_vec);
            if len <= VECTOR_SIZE * 2 {
                return finalize_lane_2_keys(a, keys0, len_vec);
            }
            a = absorb_after_two_rounds(a, load_unaligned(ptr.add(1)), len_vec);
            if len > VECTOR_SIZE * 3 {
                a = absorb_after_two_rounds(a, load_unaligned(end.sub(2)), len_vec);
            }
            finalize_lane_2_keys(a, keys0, len_vec)
        } else {
            let k_len = xor(len_vec, keys0);
            let hash = compress_65_to_128(ptr, len, seed_len, k_len);
            aes_last_zero(hash)
        }
    } else {
        let prepared = lane_end(lane_start(seed_with_len(seed, len), ld(KEYS.as_ptr())));
        compress_large::<true>(ptr, len, prepared)
    }
}

#[cfg(feature = "std")]
#[inline(always)]
pub(crate) unsafe fn compress_all_hasher(input: &[u8], state: State) -> State {
    let len = input.len();
    let ptr = input.as_ptr() as *const State;

    if len <= VECTOR_SIZE {
        let len_vec = dup_u8(len as u8);
        let prepared = lane_start(state, xor(ld(KEYS.as_ptr()), len_vec));
        let block = if len != 0 {
            get_partial(ptr, len)
        } else {
            cold_path();
            create_empty()
        };
        return lane_end(lane_absorb_inline(prepared, block));
    }

    if len <= VECTOR_SIZE * 8 {
        let len_vec = dup_u8(len as u8);
        let k_len = xor(ld(KEYS.as_ptr()), len_vec);
        if len <= VECTOR_SIZE * 4 {
            compress_upto_64(ptr, len, lane_start(state, k_len), k_len)
        } else {
            let prepared = lane_end(lane_start(state, k_len));
            compress_65_to_128(ptr, len, prepared, k_len)
        }
    } else {
        let prepared = lane_end(lane_start(xor(state, ld(KEYS.as_ptr())), load_len(len)));
        compress_large::<false>(ptr, len, prepared)
    }
}

// Inputs of 65 to 128 bytes: 4 parallel lanes, 2 blocks per lane separated by 2 AES rounds
// (blocking 1-round 2^-6 differential collisions) + fused 4-lane merge (17 AES ops vs 20 in v4).
#[inline(always)]
unsafe fn compress_65_to_128(ptr: *const State, len: usize, seed: State, spacer: State) -> State {
    let tail = ptr.cast::<u8>().add(len - VECTOR_SIZE * 4).cast::<State>();
    let mut lanes = [seed; 4];
    for i in 0..4 {
        lanes[i] = lane_start(seed, load_unaligned(ptr.add(i)));
    }
    for i in 0..4 {
        lanes[i] = lane_end(absorb_after_two_rounds(lanes[i], load_unaligned(tail.add(i)), spacer));
    }
    merge_4_chain_inline(lanes, spacer)
}

// Non-asm variant of merge_4_chain for inline 65..128B path to keep InlineCost low.
// Uses `len_vec` in the first spacer round so cross-length differences can never be cancelled.
#[inline(always)]
unsafe fn merge_4_chain_inline(lanes: [State; 4], key: State) -> State {
    let mut a = lane_start(lanes[0], key);
    a = lane_absorb_inline(a, lanes[1]);
    a = lane_absorb_inline(a, lanes[2]);
    lane_end(lane_absorb_inline(a, lanes[3]))
}

// Inputs of 17 to 64 bytes: compact early-exit fallthrough keeps inlined code tiny!
// Uses 2 rounds between consecutive blocks so sparse differences (even 6-8 bit pairwise) can never cancel.
#[cfg(feature = "std")]
#[inline(always)]
unsafe fn compress_upto_64(ptr: *const State, len: usize, prepared_lane: State, spacer: State) -> State {
    let end = ptr.cast::<u8>().add(len).cast::<State>();
    let mut a = lane_absorb_inline(prepared_lane, load_unaligned(ptr));
    a = absorb_after_two_rounds(a, load_unaligned(end.sub(1)), spacer);
    if len > VECTOR_SIZE * 2 {
        a = absorb_after_two_rounds(a, load_unaligned(ptr.add(1)), spacer);
        if len > VECTOR_SIZE * 3 {
            a = absorb_after_two_rounds(a, load_unaligned(end.sub(2)), spacer);
        }
    }
    lane_end(a)
}

#[inline(always)]
unsafe fn absorb_after_two_rounds(lane: State, block: State, spacer: State) -> State {
    lane_absorb_inline(lane_absorb_inline(lane, spacer), block)
}

// Fused 4-lane merge that leaves EVERY lane with >= 2 full AES rounds (and distinct round counts 5, 4, 3, 2).
// Applying `aes_last_zero` yields >= 3 rounds for every lane with ZERO extra eors on ARM64!
// Bit-for-bit identical on ARM64 and x86_64: F(F(F(F(l0) ^ l1) ^ l2) ^ l3).
#[inline(always)]
pub(crate) unsafe fn merge_4_chain(lanes: [State; 4]) -> State {
    let mut a = lane_start(lanes[0], create_empty());
    a = lane_absorb(a, lanes[1]);
    a = lane_absorb(a, lanes[2]);
    lane_end(lane_absorb(a, lanes[3]))
}

// Fused 8-lane merge: 4 parallel level-1 folds + 4-lane chain (total 8 AES rounds, leaving every lane >= 2 full rounds).
#[cfg(not(all(feature = "hybrid", any(target_arch = "x86", target_arch = "x86_64"))))]
#[inline(always)]
unsafe fn merge_8_fused(lanes: [State; 8]) -> State {
    let m = [
        aes_encrypt(lanes[0], lanes[4]),
        aes_encrypt(lanes[1], lanes[5]),
        aes_encrypt(lanes[2], lanes[6]),
        aes_encrypt(lanes[3], lanes[7]),
    ];
    merge_4_chain(m)
}

// Fused 16-lane merge: 8 parallel level-1 + 4 parallel level-2 + 4-lane chain (17 AES ops vs 25 in v4).
#[cfg(not(all(feature = "hybrid", any(target_arch = "x86", target_arch = "x86_64"))))]
#[inline(always)]
unsafe fn merge_16_fused(lanes: [State; 16]) -> State {
    let mut m = [lanes[0]; 8];
    for i in 0..8 {
        m[i] = aes_encrypt(lanes[i], lanes[i + 8]);
    }
    merge_8_fused(m)
}

// Inputs of more than 128 bytes.
#[allow(improper_ctypes_definitions)]
#[inline(never)]
unsafe extern "C" fn compress_large<const GXHASH: bool>(ptr: *const State, len: usize, seed: State) -> State {
    let hash = if len <= VECTOR_SIZE * 32 {
        // 129..512 bytes: 4 lanes (low merge overhead!)
        compress_lanes_4(ptr, len, seed)
    } else if len <= VECTOR_SIZE * 128 {
        // 513..2048 bytes: 8 lanes 2x-unrolled (saturates L1D load & AES pipes!)
        compress_lanes_8(ptr, len, seed)
    } else {
        return compress_16::<GXHASH>(ptr, len, seed);
    };
    if GXHASH { aes_last_zero(hash) } else { hash }
}

#[cfg(not(all(feature = "hybrid", any(target_arch = "x86", target_arch = "x86_64"))))]
#[inline(always)]
unsafe fn compress_lanes_4(ptr: *const State, len: usize, seed: State) -> State {
    const L: usize = 4;
    let last = ptr.cast::<u8>().add(len - L * VECTOR_SIZE).cast::<State>();
    let mut lanes = [seed; L];
    for i in 0..L {
        lanes[i] = lane_start(seed, load_unaligned(ptr.add(i)));
    }
    let mut ptr = ptr.add(L);
    while ptr < last {
        for i in 0..L {
            lanes[i] = lane_absorb(lanes[i], load_unaligned(ptr.add(i)));
        }
        ptr = ptr.add(L);
    }
    for i in 0..L {
        lanes[i] = lane_end(lane_absorb(lanes[i], load_unaligned(last.add(i))));
    }
    merge_4_chain(lanes)
}

#[cfg(not(all(feature = "hybrid", any(target_arch = "x86", target_arch = "x86_64"))))]
#[inline(always)]
unsafe fn compress_lanes_8(ptr: *const State, len: usize, seed: State) -> State {
    const L: usize = 8;
    let last = ptr.cast::<u8>().add(len - L * VECTOR_SIZE).cast::<State>();
    let mut lanes = [seed; L];
    for i in 0..L {
        lanes[i] = lane_start(seed, load_unaligned(ptr.add(i)));
    }
    let mut ptr = ptr.add(L);
    if len > 3 * L * VECTOR_SIZE {
        let last2 = last.sub(L);
        while ptr < last2 {
            for i in 0..L {
                lanes[i] = lane_absorb(lanes[i], load_unaligned(ptr.add(i)));
            }
            for i in 0..L {
                lanes[i] = lane_absorb(lanes[i], load_unaligned(ptr.add(L + i)));
            }
            ptr = ptr.add(2 * L);
        }
    }
    while ptr < last {
        for i in 0..L {
            lanes[i] = lane_absorb(lanes[i], load_unaligned(ptr.add(i)));
        }
        ptr = ptr.add(L);
    }
    for i in 0..L {
        lanes[i] = lane_end(lane_absorb(lanes[i], load_unaligned(last.add(i))));
    }
    merge_8_fused(lanes)
}

#[cfg(not(all(feature = "hybrid", any(target_arch = "x86", target_arch = "x86_64"))))]
#[allow(improper_ctypes_definitions)]
#[inline(never)]
unsafe extern "C" fn compress_16<const GXHASH: bool>(ptr: *const State, len: usize, seed: State) -> State {
    const L: usize = 16;
    let last = ptr.cast::<u8>().add(len - L * VECTOR_SIZE).cast::<State>();
    let mut lanes = [seed; L];
    for i in 0..L {
        lanes[i] = lane_start(seed, load_unaligned(ptr.add(i)));
    }
    let mut ptr = ptr.add(L);
    while ptr < last {
        for i in 0..L {
            lanes[i] = lane_absorb(lanes[i], load_unaligned(ptr.add(i)));
        }
        ptr = ptr.add(L);
    }
    for i in 0..L {
        lanes[i] = lane_end(lane_absorb(lanes[i], load_unaligned(last.add(i))));
    }
    let hash = merge_16_fused(lanes);
    if GXHASH { aes_last_zero(hash) } else { hash }
}

#[cfg(test)]
mod tests {

    use super::*;
    use rand::Rng;

    #[test]
    fn all_blocks_are_consumed() {
        for s in 1..1200 {
            let mut bytes = vec![42u8; s];
            let ref_hash = gxhash32(&bytes, 0);

            for i in 0..bytes.len() {
                let swap = bytes[i];
                bytes[i] = 82;
                let new_hash = gxhash32(&bytes, 0);
                bytes[i] = swap;

                assert_ne!(ref_hash, new_hash, "byte {i} not processed for input of size {s}");
            }
        }
    }

    #[test]
    fn add_zeroes_mutates_hash() {
        let mut bytes = [0u8; 1200];

        let mut rng = rand::thread_rng();
        rng.fill(&mut bytes[..32]);

        let mut ref_hash = 0;

        for i in 32..100 {
            let new_hash = gxhash32(&mut bytes[..i], 0);
            assert_ne!(ref_hash, new_hash, "Same hash at size {i} ({new_hash})");
            ref_hash = new_hash;
        }
    }

    #[test]
    fn does_not_hash_outside_of_bounds() {
        let mut bytes = [0u8; 1200];
        const OFFSET: usize = 100;

        let mut rng = rand::thread_rng();
        rng.fill(bytes.as_mut_slice());

        for i in 1..1000 {
            let hash = gxhash32(&bytes[OFFSET..i+OFFSET], 42);
            // We change the bytes right before and after the input slice. It shouldn't alter the hash.
            rng.fill(&mut bytes[..OFFSET]);
            rng.fill(&mut bytes[i+OFFSET..]);
            let new_hash = gxhash32(&bytes[OFFSET..i+OFFSET], 42);
            assert_eq!(new_hash, hash, "Hashed changed for input size {i} ({new_hash} != {hash})");
        }
    }

    #[test]
    fn hash_of_zero_is_not_zero() {
        assert_ne!(0, gxhash32(&[0u8; 0], 0));
        assert_ne!(0, gxhash32(&[0u8; 1], 0));
        assert_ne!(0, gxhash32(&[0u8; 1200], 0));
    }

    #[test]
    fn is_stable() {
        // Hashes must be the same on all platforms, with or without the hybrid feature
        let data: Vec<u8> = (0..4242usize).map(|i| (i * 31 + 7) as u8).collect();
        let seeds = [0i64, 42, -1, i64::MIN];
        let expected: [(usize, [u64; 4]); 22] = [
            (0, [0x8a4c91d824eeab86, 0x93eaef638e0633dd, 0x015c7b4ea9fee766, 0xf76a4eaec80678ea]),
            (1, [0xdfdb3ca7fb4558e0, 0xf1b0513f53df4b7b, 0x37e6c31c114ebce2, 0xb5f2d01ca0c6da67]),
            (7, [0x73487e420ad7a91a, 0xf25b832dab3f3974, 0x3276e6b3e9061913, 0xe1a59aa6e0a70b42]),
            (15, [0xb954ae24d9a63188, 0xbef678b5a0bc51c0, 0xc15e9bd4f6bded33, 0xc58d1578480d60c1]),
            (16, [0xddea3d200ac086f5, 0x608f621c98e833a8, 0xe73f05449f064b3f, 0xbfe987803da77fec]),
            (17, [0x6e7c8136b63aaed6, 0xb3a06cabca8e03f2, 0x5760e8bbad2898c0, 0x3a2571309933029e]),
            (31, [0xf636d62c7376b730, 0x53548f5d98ab4c7f, 0x8fccdab5a8e4369e, 0xeac064154437ee0b]),
            (32, [0xf6387c691fabf80d, 0x72d9cb3de96931f8, 0x62bb5e6a4ad8785b, 0x70f91969f3322289]),
            (33, [0x5d56424f759b0248, 0xcd14117ab96fde1e, 0xd28b9a94d55ec401, 0x02e074457b00d7b7]),
            (48, [0x6a63668c11167faa, 0x1357c484edc6846a, 0xcc03e42ff20d0a80, 0x4be6e8bfe3c3ac03]),
            (49, [0x023457b8164c12f5, 0xcd10b7660f42812e, 0x435b4b7493344a11, 0x339edbb92a24dfd2]),
            (64, [0xbb560b86c2cf410a, 0x79b7768464a1fb34, 0x6bfe456efa4c4f95, 0xa816c0fddf7aa107]),
            (65, [0x815df6f18a5639fe, 0x4e757cccfd0fd8a3, 0x367fc540bb7e7045, 0x739236d469133f72]),
            (96, [0x1089659850b4b5c8, 0xab5142ed75b50a56, 0x30f8cb247db3d32a, 0x21c928bb505b227c]),
            (97, [0x2dc6d1483245ff96, 0xe0c468705e322c4c, 0x275f1a57fcaa066d, 0x935b32022f260fa8]),
            (128, [0x732bee6e78b4fb9c, 0xb9056167c13074f3, 0xef7bed353cf0a082, 0xda18e4a2c5965af8]),
            (129, [0x9f4f0bc68771f06e, 0xeb9d9dc97b759d5e, 0xace4c6aebfd62480, 0x8b65ba7036bab74d]),
            (256, [0x0b6303fe1982e434, 0x5e998aad835ac68c, 0xefd646c99a754f73, 0x76c90ad3b08d5ff3]),
            (257, [0xeff9f2861ebfaa13, 0x073aad6f4b4cb91f, 0x310700c4cbed956f, 0xec66e6fc2b7f6552]),
            (1024, [0xbbbc1e82735dd914, 0xfac77cebb578f783, 0xdf4cd94b382e41bb, 0xe152ba689376d55a]),
            (1025, [0xbb62046b45f03eee, 0x458573ccfc264f81, 0xe52cfc755e918358, 0x4283b83e4646fa35]),
            (4242, [0x947ca690cf7f5404, 0x51480d77f108e68c, 0x88fc9e55b293a2f0, 0xd4581b7db8d52a36]),
        ];
        for (len, hashes) in expected {
            for (seed, hash) in seeds.iter().zip(hashes) {
                assert_eq!(hash, gxhash64(&data[..len], *seed), "len {len}, seed {seed}");
            }
        }
        assert_eq!(967542313, gxhash32(b"Hello World", 0));
        assert_eq!(0x5abf5dcd60ca0383c2b7744939ab8629, gxhash128(b"Hello World", 0));
    }

    #[test]
    fn inputs_of_different_lengths_do_not_collide() {
        for seed in [0, 42, -1] {
            // A 16-byte input ending with 0xFF vs the 15-byte input with all bytes incremented
            let mut a = [0u8; 16];
            a[15] = 0xFF;
            assert_ne!(gxhash64(&a, seed), gxhash64(&[1u8; 15], seed));
            // A 15-byte input vs the same bytes followed by its padding
            let b: Vec<u8> = (0..15).collect();
            let mut c = b.clone();
            c.push(15);
            assert_ne!(gxhash64(&b, seed), gxhash64(&c, seed));
            // A 31-byte input vs the 32-byte input made of its padded first 15 bytes and its last 16 bytes
            let d: Vec<u8> = (0..31u8).map(|i| i.wrapping_mul(37).wrapping_add(11)).collect();
            let mut e: Vec<u8> = d[..15].iter().map(|x| x.wrapping_add(15)).collect();
            e.push(15);
            e.extend_from_slice(&d[15..]);
            assert_ne!(gxhash64(&d, seed), gxhash64(&e, seed));
        }
    }

    // Keys with a few bits set, of the same length or not. A difference of a few bits that went through a
    // single AES round is still sparse, and can be cancelled by the sparse difference of another block.
    #[test]
    fn sparse_inputs_do_not_collide() {
        fn flip_bits(key: &mut [u8], start: usize, bits_left: usize, hashes: &mut Vec<u64>) {
            hashes.push(gxhash64(key, 0));
            if bits_left == 0 {
                return;
            }
            for i in start..key.len() * 8 {
                key[i / 8] ^= 1 << (i % 8);
                flip_bits(key, i + 1, bits_left - 1, hashes);
                key[i / 8] ^= 1 << (i % 8);
            }
        }
        fn assert_no_collisions(mut hashes: Vec<u64>) {
            let count = hashes.len();
            hashes.sort_unstable();
            hashes.dedup();
            assert_eq!(count, hashes.len(), "some sparse inputs collide");
        }
        // Up to 2 bits set, all lengths in the same set
        let mut hashes = Vec::new();
        for len in 0..=40 {
            flip_bits(&mut vec![0u8; len], 0, 2, &mut hashes);
        }
        assert_no_collisions(hashes);
        let mut hashes = Vec::new();
        flip_bits(&mut vec![0u8; 64], 0, 2, &mut hashes);
        assert_no_collisions(hashes);
        let mut hashes = Vec::new();
        flip_bits(&mut vec![0u8; 20], 0, 3, &mut hashes);
        assert_no_collisions(hashes);
    }

    #[test]
    fn no_seed_independent_half_swap_or_short_differentials() {
        let mut k0 = [0u8; 16];
        for i in 0..4 {
            k0[i * 4..(i + 1) * 4].copy_from_slice(&KEYS[i].to_le_bytes());
        }
        let swap64 = |b: [u8; 16]| {
            let mut o = [0u8; 16];
            o[0..8].copy_from_slice(&b[8..16]);
            o[8..16].copy_from_slice(&b[0..8]);
            o
        };
        let xor16 = |a: [u8; 16], b: [u8; 16]| {
            let mut o = [0u8; 16];
            for i in 0..16 { o[i] = a[i] ^ b[i]; }
            o
        };
        // Guard against 64-bit half-swap AES symmetry on 17..=128B even if KEYS[0] is cancelled in block 0.
        let a = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16];
        let b = [21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36];
        for &len in &[32usize, 64, 128] {
            let mut x = vec![0u8; len];
            let mut y = vec![0u8; len];
            if len <= 64 {
                x[0..16].copy_from_slice(&xor16(k0, a));
                y[0..16].copy_from_slice(&xor16(k0, swap64(a)));
                for blk in 1..(len / 16) {
                    x[blk * 16..(blk + 1) * 16].copy_from_slice(&b);
                    y[blk * 16..(blk + 1) * 16].copy_from_slice(&swap64(b));
                }
            } else {
                for lane in 0..4 {
                    x[lane * 16..(lane + 1) * 16].copy_from_slice(&xor16(k0, a));
                    y[lane * 16..(lane + 1) * 16].copy_from_slice(&xor16(k0, swap64(a)));
                    x[(lane + 4) * 16..(lane + 5) * 16].copy_from_slice(&b);
                    y[(lane + 4) * 16..(lane + 5) * 16].copy_from_slice(&swap64(b));
                }
            }
            for s in 0..64i64 {
                assert_ne!(gxhash128(&y, s), gxhash128(&x, s).rotate_left(64), "half-swap symmetry at len={len}");
            }
        }
        // Guard against 1-round 2^-6 AES DDT differential collisions on 65..=128B.
        // din=0x01 -> dout=0x1f -> MixColumns(col0, row0) = [0x3e, 0x1f, 0x1f, 0x21].
        let x = vec![0x42u8; 128];
        let mut y = x.clone();
        y[0] ^= 0x01;
        y[64] ^= 0x3e;
        y[65] ^= 0x1f;
        y[66] ^= 0x1f;
        y[67] ^= 0x21;
        for s in 0..1024i64 {
            assert_ne!(gxhash128(&x, s), gxhash128(&y, s), "1-round differential collision at len=128, seed={s}");
        }
    }
}
