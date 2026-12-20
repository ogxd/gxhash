use std::time::Duration;
use std::alloc::{alloc, dealloc, Layout};
use std::slice;
use std::hash::{BuildHasher, Hasher};

use criterion::measurement::WallTime;
use criterion::{criterion_group, criterion_main, Criterion, Throughput, PlotConfiguration, AxisScale, BenchmarkGroup, BenchmarkId};
use std::hint::black_box;
use rand::Rng;

use gxhash::*;

fn benchmark<F>(c: &mut BenchmarkGroup<WallTime>, data: &[u8], name: &str, delegate: F)
    where F: Fn(&[u8], i32) -> u64
{
    for i in 1.. {
        let len = usize::pow(4, i);
        if len > data.len() {
            break;
        }  

        c.throughput(Throughput::Bytes(len as u64));

        let slice = &data[0..len]; // Aligned
        // let slice = &data[1..len]; // Unaligned
        c.bench_with_input(BenchmarkId::new(name, len), slice, |bencher, input| {
            bencher.iter(|| black_box(delegate(black_box(input), 42)))
        });
    }
}

fn benchmark_all(c: &mut Criterion) {
    let mut rng = rand::thread_rng();

    // Allocate 32-bytes-aligned
    let layout = Layout::from_size_align(300_000, 32).unwrap();
    let ptr = unsafe { alloc(layout) };
    let slice: &mut [u8] = unsafe { slice::from_raw_parts_mut(ptr, layout.size()) };

    // Fill with random bytes
    rng.fill(slice);

    let mut group = c.benchmark_group("all");
    let plot_config = PlotConfiguration::default().summary_scale(AxisScale::Logarithmic);
    group.plot_config(plot_config);

    // GxHash
    let gxhash_name = if cfg!(feature = "hybrid") { "GxHash-Hybrid" } else { "GxHash" };
    benchmark(&mut group, slice, gxhash_name, |data: &[u8], seed: i32| -> u64 {
        gxhash64(data, seed as i64)
    });

    // XxHash (XXH3, SIMD-accelerated via xxhash-rust)
    benchmark(&mut group, slice, "XxHash (XXH3)", |data: &[u8], seed: i32| -> u64 {
        xxhash_rust::xxh3::xxh3_64_with_seed(data, seed as u64)
    });

    // FoldHash (fast & quality)
    let foldhash_fast = foldhash::fast::RandomState::default();
    benchmark(&mut group, slice, "FoldHash (fast)", |data: &[u8], _: i32| -> u64 {
        foldhash_fast.hash_one(data)
    });

    let foldhash_quality = foldhash::quality::RandomState::default();
    benchmark(&mut group, slice, "FoldHash (quality)", |data: &[u8], _: i32| -> u64 {
        foldhash_quality.hash_one(data)
    });

    // RapidHash (fast)
    let rapidhash_fast = rapidhash::fast::RandomState::default();
    benchmark(&mut group, slice, "RapidHash (fast)", |data: &[u8], _: i32| -> u64 {
        rapidhash_fast.hash_one(data)
    });

    // FxHash (rustc-hash)
    let fx_hasher = rustc_hash::FxBuildHasher::default();
    benchmark(&mut group, slice, "FxHash (rustc_hash)", |data: &[u8], _: i32| -> u64 {
        fx_hasher.hash_one(data)
    });

    // AHash (construct RandomState outside the timed closure)
    let ahash_hasher = ahash::RandomState::with_seed(42);
    benchmark(&mut group, slice, "AHash", |data: &[u8], _: i32| -> u64 {
        ahash_hasher.hash_one(data)
    });

    // T1ha0
    benchmark(&mut group, slice, "T1ha0", |data: &[u8], seed: i32| -> u64 {
        t1ha::t1ha0(data, seed as u64)
    });

    // FNV-1a
    benchmark(&mut group, slice, "FNV-1a", |data: &[u8], seed: i32| -> u64 {
        let mut fnv_hasher = fnv::FnvHasher::with_key(seed as u64);
        fnv_hasher.write(data);
        fnv_hasher.finish()
    });

    // HighwayHash
    benchmark(&mut group, slice, "HighwayHash", |data: &[u8], _: i32| -> u64 {
        use highway::{HighwayHasher, HighwayHash};
        HighwayHasher::default().hash64(data)
    });

    group.finish();

    // Free benchmark data
    unsafe { dealloc(ptr, layout) };
}

criterion_group! {
    name = benches;
    config = Criterion::default()
        .sample_size(1000)
        .measurement_time(Duration::from_secs(2));
    targets = benchmark_all,
}
criterion_main!(benches);