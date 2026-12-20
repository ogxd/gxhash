# GxHash
[![Build & Test](https://github.com/ogxd/gxhash/actions/workflows/build_test.yml/badge.svg)](https://github.com/ogxd/gxhash/actions/workflows/build_test.yml)
[![Cross Compile](https://github.com/ogxd/gxhash/actions/workflows/cross_compile.yml/badge.svg)](https://github.com/ogxd/gxhash/actions/workflows/cross_compile.yml)
[![Rust Version Compatibility](https://github.com/ogxd/gxhash/actions/workflows/rust_version.yml/badge.svg)](https://github.com/ogxd/gxhash/actions/workflows/rust_version.yml)

GxHash is a fast, full-quality non-cryptographic hashing algorithm and Rust `HashMap`/`HashSet` hasher for modern x86-64 (`AES-NI` + `SSE2`) and ARM64 (`AES` + `NEON`) CPUs.

Across our benchmarks, GxHash is the fastest hash function passing all 46 quality and strict bit-by-bit avalanche tests at every input size from 4 B to 32 KiB, reaching 178 GiB/s on Apple M5 Pro (ARM64) and 114 GiB/s on Intel Xeon 6975P-C (x86-64, where it is fastest overall at every size and ~60% faster than hardware-AES `AHash`). Used in `HashSet`, it achieves 0.72 ns (ARM64) / 1.34 ns (x86-64) lookups for `u64` and 1.98 ns / 3.15 ns for 30 B strings, running 2x to 4x faster than FoldHash, RapidHash, FxHash, and XXH3 on strings, and 6x to 23x faster than Rust's default SipHash.

**[Features](#features) | [Usage](#usage) | [Benchmarks](#benchmarks) | [Important Considerations](#important-considerations) | [Contributing](#contributing)**

## Features

### Fast 🚀
GxHash uses hardware AES instructions, wide instruction-level parallelism (up to 16 parallel lanes), compact inlined code for inputs up to 128 bytes, and page-checked 16-byte SIMD loads.

See the [Benchmarks](#benchmarks) below for full throughput, `HashSet`, and quality numbers.

### Full Statistical Quality 🗿
Every byte goes through hardware AES rounds. GxHash passes [SMHasher](https://github.com/rurban/smhasher) and all 46 tests in this repository's quality suite, including strict bit-by-bit avalanche (SAC) on both `u64` and byte slices (4 B to 128 B), bit and value distribution, sparse flipped-bit differentials, and permutation/powerset collision checks.

Check out the [paper](https://github.com/ogxd/gxhash-rust/blob/main/article/article.pdf) for technical details.

### Zero Runtime Dependencies 📦
GxHash has no runtime dependencies (only a compile-time `rustversion` check) and supports `no_std`. The `Hasher` and `HashMap`/`HashSet` convenience types require `std`, enabled by default.

## Usage
```bash
cargo add gxhash
```

Used directly as a hash function:
```rust
let bytes: &[u8] = "hello world".as_bytes();
let seed = 1234;
println!(" 32-bit hash: {:x}", gxhash::gxhash32(&bytes, seed));
println!(" 64-bit hash: {:x}", gxhash::gxhash64(&bytes, seed));
println!("128-bit hash: {:x}", gxhash::gxhash128(&bytes, seed));
```

Used as a drop-in `HashMap` / `HashSet` hasher (via [`Hasher`](core::hash::Hasher) and `GxBuildHasher`):
```rust
use gxhash::{HashMap, HashMapExt};

let mut map: HashMap<&str, i32> = HashMap::new();
map.insert("answer", 42);
```

## Benchmarks

[![Benchmark](https://github.com/ogxd/gxhash/actions/workflows/bench.yml/badge.svg)](https://github.com/ogxd/gxhash/actions/workflows/bench.yml)

The tables below were measured on Apple M5 Pro (`aarch64-apple-darwin`) and Intel Xeon 6975P-C (`x86_64-unknown-linux-gnu`, GitHub Actions `ubuntu-latest`) with `rustc 1.100.1` and `-C target-cpu=native`, using the commands in this repo:
```bash
# Throughput across 4 B..32 KiB (add --features bench-md or --features bench-plot)
cargo bench --bench throughput --features bench-md

# HashSet::contains latency (Criterion)
cargo bench --bench hashset

# Quality & strict bit-by-bit avalanche (SAC) suite (46 tests per hasher)
cargo bench --bench quality
```

Performance depends on CPU and workload, so always benchmark in your own code if hashing is on a hot path.

### Throughput & Quality (`benches/throughput` + `benches/quality`)

Among hashers that pass all 46 quality and strict avalanche tests, GxHash is #1 at every input size from 4 B to 32 KiB on both ARM64 and x86-64. On ARM64 it beats `FoldHash (quality)` by 1.16x at 4 B, 2.48x at 32 B, 1.85x at 128 B, and 3.1x to 3.2x at 16 to 32 KiB, and beats SIMD `XXH3` (`xxhash-rust`) by 1.5x to 4.5x across all sizes. On x86-64 it is #1 overall at every size, including against reduced-quality hashes (`FxHash`, `FoldHash (fast)`, `RapidHash (fast)`), and ~60% faster than hardware-AES `AHash`.

#### ARM64 (Apple M5 Pro)

Throughput in MiB/s (higher is better; bold = fastest full-quality hasher in column):

| Algorithm | Quality (46 tests) | Seeded | 4 B | 8 B | 16 B | 32 B | 64 B | 128 B | 512 B | 2 KiB | 16 KiB | 32 KiB |
|---|:---:|:---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| **GxHash** | **✅ 46/46** | **✅** | **6,108** | **12,227** | **23,772** | **43,483** | **60,787** | **85,030** | **116,223** | **138,266** | **177,921** | **171,040** |
| FoldHash (`quality`) | ✅ 46/46 | ✅ | 5,270 | 10,771 | 20,822 | 17,505 | 28,420 | 45,851 | 49,439 | 55,280 | 54,804 | 54,935 |
| XxHash (`XXH3`) | ✅ 46/46 | ✅ | 4,133 | 8,010 | 15,421 | 20,896 | 25,769 | 27,258 | 40,861 | 44,187 | 39,574 | 39,522 |
| AHash¹ | ✅ 46/46 | ✅ | 3,166 | 6,302 | 15,296 | 15,459 | 21,456 | 21,590 | 17,561 | 10,845 | 8,546 | 8,347 |
| T1ha0 | ✅ 46/46 | ✅ | 2,533 | 4,950 | 9,306 | 16,908 | 20,468 | 26,359 | 27,578 | 24,077 | 23,634 | 23,593 |
| *FxHash (`rustc-hash`)* | ❌ 43/46 | ❌ | 5,918 | 13,169 | 26,328 | 29,672 | 37,328 | 42,383 | 36,856 | 25,956 | 24,976 | 24,884 |
| *FoldHash (`fast`)* | ❌ 39/46 | ✅ | 5,607 | 12,201 | 24,486 | 18,646 | 30,130 | 50,436 | 51,917 | 62,248 | 63,315 | 63,625 |
| *RapidHash (`fast`)* | ❌ 37/46 | ✅ | 5,319 | 11,793 | 23,730 | 24,005 | 28,530 | 40,455 | 56,031 | 62,405 | 63,182 | 65,172 |
| *FNV-1a* | ❌ 34/46 | ✅ | 730 | 851 | 927 | 970 | 997 | 963 | 1,021 | 1,023 | 1,018 | 1,020 |

#### x86-64 (Intel Xeon 6975P-C)

Throughput in MiB/s (higher is better; GxHash is #1 overall at every size from 4 B to 32 KiB):

| Algorithm | Quality (46 tests) | Seeded | 4 B | 8 B | 16 B | 32 B | 64 B | 128 B | 512 B | 2 KiB | 16 KiB | 32 KiB |
|---|:---:|:---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| **GxHash** | **✅ 46/46** | **✅** | **4,121** | **8,243** | **16,485** | **27,829** | **45,655** | **54,849** | **84,999** | **97,022** | **113,055** | **113,963** |
| T1ha0 | ✅ 46/46 | ✅ | 918 | 1,835 | 3,758 | 7,284 | 11,945 | 25,447 | 61,641 | 75,321 | 85,611 | 88,730 |
| AHash *(hw AES)* | ✅ 46/46 | ✅ | 1,486 | 2,972 | 6,589 | 11,599 | 18,354 | 24,432 | 55,104 | 67,611 | 70,990 | 71,104 |
| XxHash (`XXH3`) | ✅ 46/46 | ✅ | 2,340 | 4,658 | 10,344 | 12,911 | 19,486 | 22,376 | 19,724 | 41,421 | 60,665 | 62,976 |
| FoldHash (`quality`) | ✅ 46/46 | ✅ | 2,964 | 6,453 | 12,906 | 10,279 | 17,013 | 28,691 | 33,587 | 40,353 | 44,594 | 44,986 |
| *RapidHash (`fast`)* | ❌ 37/46 | ✅ | 3,477 | 7,420 | 14,840 | 15,344 | 15,312 | 22,508 | 33,472 | 43,440 | 45,705 | 46,426 |
| *FoldHash (`fast`)* | ❌ 39/46 | ✅ | 3,371 | 7,416 | 14,831 | 10,950 | 18,088 | 30,423 | 34,646 | 41,734 | 44,687 | 45,056 |
| *FxHash (`rustc-hash`)* | ❌ 43/46 | ❌ | 3,227 | 6,747 | 13,494 | 14,857 | 20,862 | 28,039 | 29,864 | 21,136 | 19,800 | 19,705 |
| *FNV-1a* | ❌ 34/46 | ✅ | 2,241 | 3,715 | 3,702 | 2,875 | 2,130 | 1,486 | 1,012 | 941 | 921 | 919 |

### `HashSet::contains` Latency (`benches/hashset`, Criterion)

GxHash is the fastest full-quality hasher for `HashSet<u64>` on both ARM64 (0.72 ns) and x86-64 (1.34 ns), beating `FoldHash (quality)`, hardware-AES `AHash` (1.61 ns on x86-64), `XXH3`, and Rust's default `SipHash` (6.3x to 6.5x faster). For strings from 30 B upward, it is the fastest hasher overall on both architectures: 1.98 ns / 3.15 ns on 30 B strings, 4.76 ns / 7.15 ns on 445 B strings, and 8.68 ns / 15.09 ns on 1,176 B strings (1.3x to 4.3x faster than hardware-AES `AHash`, RapidHash, FoldHash, FxHash, and XXH3; 16.7x to 23.3x faster than SipHash).

#### ARM64 (Apple M5 Pro)

Median lookup latency in nanoseconds (lower is better; bold = fastest full-quality hasher in column):

| Hasher | Quality (46 tests) | `u64` | Small string (6 B) | Medium string (30 B) | Large string (445 B) | Huge string (1,176 B) |
|---|:---:|---:|---:|---:|---:|---:|
| **GxHash** | **✅ 46/46** | **0.72 ns** | 2.32 ns | **1.98 ns** | **4.76 ns** | **8.68 ns** |
| FoldHash (`quality`) | ✅ 46/46 | 0.79 ns | **2.17 ns** | 2.50 ns | 10.30 ns | 21.18 ns |
| AHash¹ | ✅ 46/46 | 0.84 ns | 2.20 ns | 3.12 ns | 25.61 ns | 91.94 ns |
| Default (`SipHash-1-3`) | ✅ 46/46 | 4.58 ns | 5.07 ns | 7.34 ns | 74.99 ns | 202.13 ns |
| XxHash (`XXH3`) | ✅ 46/46 | 9.31 ns | 12.73 ns | 13.16 ns | 18.71 ns | 36.91 ns |
| *FxHash (`rustc-hash`)* | ❌ 43/46 | 0.70 ns | 1.95 ns | 2.13 ns | 12.61 ns | 37.04 ns |
| *FoldHash (`fast`)* | ❌ 39/46 | 0.83 ns | 1.85 ns | 2.46 ns | 9.26 ns | 19.96 ns |
| *RapidHash (`fast`)* | ❌ 37/46 | 0.70 ns | 2.02 ns | 2.42 ns | 9.24 ns | 18.98 ns |

#### x86-64 (Intel Xeon 6975P-C)

Median lookup latency in nanoseconds (lower is better; bold = fastest full-quality hasher in column):

| Hasher | Quality (46 tests) | `u64` | Small string (6 B) | Medium string (30 B) | Large string (445 B) | Huge string (1,176 B) |
|---|:---:|---:|---:|---:|---:|---:|
| **GxHash** | **✅ 46/46** | **1.34 ns** | 3.03 ns | **3.15 ns** | **7.15 ns** | **15.09 ns** |
| FoldHash (`quality`) | ✅ 46/46 | 1.35 ns | **2.60 ns** | 3.86 ns | 14.76 ns | 31.62 ns |
| AHash *(hw AES)* | ✅ 46/46 | 1.61 ns | 4.04 ns | 3.92 ns | 10.00 ns | 19.46 ns |
| Default (`SipHash-1-3`) | ✅ 46/46 | 8.72 ns | 8.30 ns | 13.06 ns | 99.37 ns | 251.70 ns |
| XxHash (`XXH3`) | ✅ 46/46 | 10.79 ns | 22.70 ns | 23.15 ns | 39.17 ns | 52.57 ns |
| *FxHash (`rustc-hash`)* | ❌ 43/46 | 1.10 ns | 2.35 ns | 3.33 ns | 16.37 ns | 49.43 ns |
| *FoldHash (`fast`)* | ❌ 39/46 | 1.09 ns | 2.48 ns | 3.33 ns | 14.39 ns | 30.76 ns |
| *RapidHash (`fast`)* | ❌ 37/46 | 1.06 ns | 2.80 ns | 3.63 ns | 16.29 ns | 30.68 ns |

### Benchmark Notes
- Crates compared: `xxhash-rust 0.8` (SIMD `xxh3` with NEON/AVX2 and inlined `0..=128 B`), `foldhash 0.2`, `rapidhash 4.5`, `rustc-hash 2.1` (unseeded `FxBuildHasher::hash_one` with no extra seed write), `ahash 0.8`, `t1ha 0.1`, `fnv 1.0`.
- ¹ `ahash 0.8` falls back to pure software on stable `aarch64` (it uses hardware AES on `x86_64`), which explains the large gap between its ARM64 and x86-64 numbers.
- `benches/throughput` uses a 5x unrolled `#[inline(never)]` loop with `black_box` on both slice and seed, shuffling input offsets across aligned and unaligned addresses. GxHash (`0..=128 B`), `xxhash-rust` (`0..=128 B`), `foldhash 0.2` (`0..=128 B`), and `rustc-hash` all inline their small-input fast paths; GxHash outlines `>128 B` (`compress_large` / `compress_16`). A Criterion-based throughput benchmark (`cargo bench --bench throughput_criterion`) is also included.
- Quality failures: `FxHash` fails strict bit-by-bit avalanche on `u64`, 4 B, and 8 B (bias ~0.49 to 0.50) and is unseeded; `FoldHash (fast)` fails strict avalanche on `u64` and 4 to 128 B; `RapidHash (fast)` fails strict avalanche and `collisions_powerset_bytes`.

## Important Considerations

### Hardware Acceleration
GxHash requires hardware AES and SIMD instructions, which are supported on most modern CPUs, but not all:
- x86 / x86-64 processors with `AES-NI` & `SSE2`
- ARM / ARM64 processors with `AES` & `NEON`

> **Warning**
> Other platforms (such as WebAssembly or RISC-V) are not supported and there is no software fallback. GxHash will fail to compile on unsupported targets (use a portable hash such as `foldhash` or `rapidhash` if you need those targets).

If you build without the required target features enabled, compilation will fail with:
```
Gxhash requires aes and sse2 intrinsics. Make sure the processor supports it and build with RUSTFLAGS="-C target-cpu=native" or RUSTFLAGS="-C target-feature=+aes,+sse2"
```

Setting `RUSTFLAGS="-C target-cpu=native"` fixes this on supported hosts.

### Hash Stability
All generated hashes for a given major version of GxHash are stable and bit-for-bit identical across all supported platforms (ARM64, x86-64, and x86-64 with `hybrid`). Output hashes may change between major versions (e.g., v4 vs v5).

### Consistency of Hashes When Using the `Hasher` Trait
The `Hasher` trait defines type-specific methods (`write_u32`, `write_u64`, etc.), allowing the implementation to avoid unknown-length overhead. Consequently, hashing four `u32` values via `GxHasher` returns a different hash than calling `gxhash128` on the same 16 bytes directly. Both APIs are independently stable within a major version.

### Safety & `unsafe` Usage
Like other hardware-accelerated SIMD crates, GxHash uses `unsafe` for `core::arch` intrinsics (`AES`, `SSE2`/`AVX2`, `NEON`) and small inline-assembly helpers, so it cannot be used in `#![forbid(unsafe_code)]` codebases. For inputs shorter than 16 bytes, GxHash uses page-checked 16-byte SIMD loads via inline assembly (the same technique used in `glibc`'s `strlen`/`memcmp` and `simdjson`): a branch checks that the 16-byte load stays within the current 4 KiB memory page, falling back to an in-bounds end-aligned load near page boundaries, and unused lanes are masked off in registers. This path is tested against `mmap` guard pages, though note that memory-checking tools such as Miri or AddressSanitizer may flag wide page-guarded loads.

### Security
GxHash is seeded (with randomized seeding in `GxBuildHasher::default()`), mixes the seed before absorbing input blocks (avoiding seed-independent compression collisions), uses a 128-bit internal state, and applies 2-round AES block separation up to 128 bytes. On larger inputs (`>128 B`), it uses 1 AES round per 16-byte block for maximum throughput, which still permits probabilistic differential multicollisions.

GxHash is not a cryptographic hash function and should not be used where cryptographic security or hardened adversarial DoS resistance is required (use `blake3`, `sha2`, or Rust's default `SipHash`). For deterministic repeatability in `GxBuildHasher`, enable the `deterministic` feature (which disables random seeding).

## Flags

### `no_std`
The `std` feature enables `GxHasher`, `GxBuildHasher`, and the `HashMap`/`HashSet` type aliases. It is enabled by default. Disable it for `no_std`:
```toml
[dependencies.gxhash]
version = "..."
default-features = false
```

### `deterministic`
Disables random seeding in `GxBuildHasher::default()`, producing deterministic hashes across runs (disables basic DoS mitigation).

### `hybrid` (experimental)
On x86-64 CPUs supporting `AVX2` + `VAES` (stable Rust 1.89+), enables 256-bit wide SIMD lanes for inputs `>128 B` while preserving bit-for-bit identical hashes.

## Contributing

- Feel free to submit PRs.
- Versioning:
  - Major: hash stability breaking changes (output hashes change for the same input)
  - Minor: API changes / removals
  - Patch: new APIs, bug fixes, and stability-preserving performance improvements

#### Useful profiling tools
- [cargo-show-asm](https://github.com/pacak/cargo-show-asm) to inspect generated assembly (`cargo asm --rust --simplify --example hello_world hello_world::gxhash`).
- [AMD μProf](https://www.amd.com/en/developer/uprof.html) / Apple Instruments for hardware counter profiling.

## Publication
> Author note:
> I'm committed to the open dissemination of scientific knowledge. In an era where access to information is more democratized than ever, I believe that science should be freely available to all – both for consumption and contribution. Traditional scientific journals often involve significant financial costs, which can introduce biases and can shift the focus from purely scientific endeavors to what is currently trendy.
>
> To counter this trend and to uphold the true spirit of research, I have chosen to share my work on "gxhash" directly on GitHub, ensuring that it's openly accessible to anyone interested. Additionally, the use of a free Zenodo DOI ensures that this research is citable and can be referenced in other works, just as traditional publications are.
>
> I strongly believe in a world where science is not behind paywalls, and I am in for a more inclusive, unbiased, and open scientific community.

Publication: [PDF](https://github.com/ogxd/gxhash-rust/blob/main/article/article.pdf)

Cite this publication / algorithm:
[![DOI](https://zenodo.org/badge/690754256.svg)](https://zenodo.org/badge/latestdoi/690754256)
