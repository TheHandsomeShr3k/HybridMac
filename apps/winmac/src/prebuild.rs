//! The pipeline pre-build, the warm-up's second half: every pipeline of the
//! title's shader pack made ahead of a run into the host pipeline library
//! the run reads (`<cache>/pipelines`), so that a first run, and a first
//! visit to any place, compiles nothing the pack lists.
//!
//! Each pack record becomes the creation stream the engine would hand the
//! device for that pipeline (`winmac_game::pipelines`), which goes through
//! the run's own code (`winmac_gpu::pipeline::Prebuild`): a pipeline is
//! only ever used if its host description is the run's, byte for byte.
//! For Metal some records give a second stream, for a use of their shaders
//! that the pack does not describe (`pipelines::Use`).
//! Records whose states cannot be named, or whose shaders are refused, are
//! counted by cause and skipped. The library is saved as it grows: an
//! interrupted pre-build keeps its work, and the next one finds those
//! pipelines there.

#[path = "metal_plan.rs"]
mod metal_plan;

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use anyhow::Result;
use winmac_game::containers::Containers;
use winmac_game::pipelines::{self, Named, Unnamed, Use};
use winmac_game::{sgd5, shaderpack};
use winmac_gpu::pipeline::{self, Prebuild};
use winmac_shader::{Container, FourCC, HwStage, native_programs};

use crate::shader::{MAX_FILE, Source, sources};
use crate::translate::lock;

/// Where a native program's container is (file and source), the stage it
/// runs as, and what its shader hands on.
type Found = (usize, usize, HwStage, Outputs);

/// One pipeline to make: a graphics or compute record of the pack, for a
/// pixel shader that several containers hold which of them, and what the
/// shaders are used for.
#[derive(Clone, Copy, Debug)]
enum Job {
    Graphics(usize, usize, Use),
    Compute(usize),
}

pub fn run(paths: &[PathBuf], threads: usize) -> Result<()> {
    let started = Instant::now();
    let metal = std::env::var("WINMAC_GPU").as_deref() == Ok("metal");
    pipeline::use_pipeline_cache(winmac_core::Config::load()?.cache_subdir("pipelines")?);
    // The files that hold shaders (or the pack itself).
    let files: Vec<(PathBuf, Vec<u8>)> = paths
        .iter()
        .flat_map(|root| {
            walkdir::WalkDir::new(root)
                .into_iter()
                .filter_map(Result::ok)
        })
        .filter(|e| e.file_type().is_file() && e.metadata().is_ok_and(|m| m.len() <= MAX_FILE))
        .filter_map(|e| Some((e.path().to_owned(), std::fs::read(e.path()).ok()?)))
        .filter(|(_, d)| d.starts_with(shaderpack::MAGIC) || !sources(d).is_empty())
        .collect();
    // It ships beside the shader databases.
    let found = (files.iter())
        .filter(|(_, d)| d.starts_with(shaderpack::MAGIC) || sgd5::is_sgd5(d))
        .find_map(|(p, d)| Some((p, shaderpack::find(d)?)));
    let Some((pack_path, pack)) = found else {
        println!("pipelines    no shader pack among the files: nothing to pre-build");
        return Ok(());
    };
    let pack = shaderpack::Pack::parse(&pack).map_err(anyhow::Error::msg)?;
    let graphics: Vec<shaderpack::Graphics> = pack.graphics().collect();
    let compute: Vec<shaderpack::Compute> = pack.compute().collect();

    // Every container by the hash instructions its native program starts
    // with, which the pack's programs start with too.
    let sources: Vec<Vec<Source>> = files.iter().map(|(_, d)| sources(d)).collect();
    let databases: Vec<Vec<sgd5::Database>> =
        files.iter().map(|(_, d)| sgd5::databases(d)).collect();
    let programs: Mutex<Containers<Found>> = Mutex::new(Containers::default());
    for (f, list) in sources.iter().enumerate() {
        // What the databases call the shader of each packed container.
        let hashes: HashMap<usize, u64> = (databases[f].iter())
            .flat_map(|db| db.shaders.iter().flatten())
            .map(|s| (s.record.offset, s.hash))
            .collect();
        let next = AtomicUsize::new(0);
        std::thread::scope(|s| {
            for _ in 0..threads.min(list.len()) {
                s.spawn(|| {
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        let Some(source) = list.get(i) else { break };
                        let Some(bytes) = source.bytes() else {
                            continue;
                        };
                        let hash = match source {
                            Source::Packed(r) => hashes.get(&r.offset).copied(),
                            Source::Raw { .. } => None,
                        };
                        let out = Outputs::of(&bytes);
                        for (id, stage) in program_ids(&bytes) {
                            lock(&programs).add(id, (f, i, stage, out), hash);
                        }
                    }
                });
            }
        });
    }
    let mut programs = programs.into_inner().unwrap_or_else(|e| e.into_inner());
    programs.sort();
    let databases: Vec<sgd5::Database> = databases.into_iter().flatten().collect();
    let named = Named::find(&pack, &databases);
    eprintln!(
        "{}: shader pack, {} graphics and {} compute pipelines; states named: {} depth-stencil, {} rasteriser, {} blend",
        pack_path.display(),
        graphics.len(),
        compute.len(),
        named.depth.len(),
        named.raster.len(),
        named.blend.len(),
    );

    let container = |(f, i, stage, _): Found| -> Option<(Vec<u8>, HwStage)> {
        let bytes = sources[f][i].bytes()?;
        // As the title passes it: the container's own size.
        let size = u32::from_le_bytes(bytes.get(0x18..0x1c)?.try_into().ok()?) as usize;
        Some((bytes.get(..size)?.to_vec(), stage))
    };
    // The shader a record names, and the `n`th container of its pixel shader, which it does not name.
    let first_shader = |code: &[u8], hash: u64| programs.named(code, hash).and_then(container);
    let pixel_shader =
        |code: &[u8], n: usize| Some(programs.all(code).nth(n).and_then(container)?.0);
    // A job's pipeline, or why it has none.
    let prepare = |job: Job| -> Result<Prebuild, String> {
        let (g, n, purpose) = match job {
            Job::Graphics(i, n, purpose) => (&graphics[i], n, purpose),
            Job::Compute(i) => {
                let c = &compute[i];
                let (cs, _) =
                    first_shader(c.stage.program, c.shader_hash).ok_or("shader not found")?;
                return Ok(Prebuild::compute(&cs));
            }
        };
        let [ps, vs, gs, ..] = g.stages;
        if g.stages[3..].iter().any(Option::is_some) {
            return Err("stages other than vertex, mesh and pixel".into());
        }
        let (first, stage) = vs
            .or(gs)
            .and_then(|s| first_shader(s.program, g.shader_hash))
            .ok_or("shader not found")?;
        let pixel = match ps {
            Some(ps) => Some(pixel_shader(ps.program, n).ok_or("shader not found")?),
            None => None,
        };
        let mesh = match stage {
            HwStage::Ms => true,
            HwStage::Vs => false,
            _ => return Err("first stage not a vertex or mesh shader".into()),
        };
        let stream = pipelines::stream(g, purpose, &named, &first, mesh, pixel.as_deref())
            .map_err(|u| {
                match u {
                    Unnamed::DepthStencil => "depth-stencil state not named",
                    Unnamed::Rasterizer => "rasteriser state not named",
                    Unnamed::Blend => "blend state not named",
                    Unnamed::Metadata => "metadata not read",
                }
                .to_owned()
            })?;
        // SAFETY: the stream points at `first`, `pixel` and its own input
        // elements, all alive here.
        Ok(unsafe { Prebuild::graphics(stream.bytes()) })
    };

    // A job's shaders as a run names them (diagnostics).
    let shaders_of = |job: Job| {
        let stages: Vec<(&str, Option<Vec<u8>>)> = match job {
            Job::Compute(i) => {
                let c = &compute[i];
                let cs = first_shader(c.stage.program, c.shader_hash);
                vec![("compute", cs.map(|(c, _)| c))]
            }
            Job::Graphics(i, n, _) => {
                let g = &graphics[i];
                let [ps, vs, gs, ..] = g.stages;
                let first = vs.map(|s| ("vertex", s)).or(gs.map(|s| ("mesh", s)));
                (first.into_iter())
                    .map(|(stage, s)| {
                        let c = first_shader(s.program, g.shader_hash);
                        (stage, c.map(|(c, _)| c))
                    })
                    .chain(ps.map(|s| ("pixel", pixel_shader(s.program, n))))
                    .collect()
            }
        };
        let names: Vec<String> = (stages.iter())
            .map(|(stage, container)| match container {
                Some(c) => format!("{stage} {}", &blake3::hash(c).to_hex()[..16]),
                None => format!("{stage} ?"),
            })
            .collect();
        format!("[{}]", names.join(", "))
    };
    let mut jobs: Vec<Job> = (0..compute.len()).map(Job::Compute).collect();
    let mut others: Vec<Job> = Vec::new();
    for (i, g) in graphics.iter().enumerate() {
        let [ps, vs, gs, ..] = g.stages;
        let first = vs
            .or(gs)
            .and_then(|s| programs.named(s.program, g.shader_hash));
        let clips = first.is_some_and(|(.., out)| out.clips);
        let pixel: Vec<Found> = ps.map_or(Vec::new(), |s| programs.all(s.program).collect());
        for n in 0..pixel.len().max(1) {
            jobs.push(Job::Graphics(i, n, Use::Own));
            // Metal builds neither the rasteriser nor the depth-stencil
            // state into a pipeline, so what is known of the other uses is
            // enough there, and only there.
            if metal && let Some((.., out)) = pixel.get(n) {
                let other = pipelines::other_use(g, &named, clips, out.targets);
                others.extend(other.map(|purpose| Job::Graphics(i, n, purpose)));
            }
        }
    }
    jobs.append(&mut others);
    // Diagnostics, `WINMAC_PREBUILD_KEYS=<file>`: make nothing, list each
    // record's key (what a run lists pipelines by) with its shaders and
    // state as a run's `WINMAC_PIPELINE_LOG` has them, or why it is
    // skipped; and the records each source named states for.
    let keys_only = std::env::var_os("WINMAC_PREBUILD_KEYS");
    if keys_only.is_some() {
        let mut by: BTreeMap<(&str, &str), usize> = BTreeMap::new();
        for g in &graphics {
            for (kind, h) in [
                ("depth-stencil", g.depth_stencil_hash),
                ("rasteriser", g.rasterizer_hash),
                ("blend", g.blend_hash),
            ] {
                *by.entry((kind, named.source.get(&h).copied().unwrap_or("not named")))
                    .or_default() += 1;
            }
        }
        for ((kind, source), n) in by {
            println!("  {kind:<14} {source:<12} {n:>6} records");
        }
    }
    let skipped: Mutex<BTreeMap<String, usize>> = Mutex::new(BTreeMap::new());
    let skip = |why: String| *lock(&skipped).entry(why).or_default() += 1;
    // The workshop's pass (tools/shader-werkstatt): `WINMAC_WARM_METAL=all|recent|part` makes the pack's
    // pipelines for this Mac's GPU in `WINMAC_METAL_CACHE`. `part` takes the keys (one per line, at most
    // 8192) of the file `WINMAC_WARM_METAL_LIST` names, so that the work can be cut into blocks and resumed.
    // With `WINMAC_METAL_IR_ONLY=1` the bridge only converts the programs and compiles nothing.
    if let Some(raw) = std::env::var_os("WINMAC_WARM_METAL") {
        anyhow::ensure!(keys_only.is_none(), "choose diagnostics or native preparation");
        anyhow::ensure!(
            std::env::var("WINMAC_GPU").as_deref() == Ok("metal")
                && std::env::var("WINMAC_METAL_CACHE").is_ok_and(|v| !v.is_empty() && v != "0")
                && std::env::var_os("WINMAC_METAL_NO_CACHE").is_none()
                && std::env::var_os("WINMAC_METAL_ARCHIVE_REBUILD").is_none()
                && std::env::var_os("MTL_DEBUG_LAYER").is_none()
                && std::env::var_os("MTL_SHADER_VALIDATION").is_none(),
            "a writable native Metal cache with sidecar mode is required"
        );
        let label = raw.to_str().ok_or_else(||anyhow::anyhow!("unknown selection"))?;
        let subset = std::env::var_os("WINMAC_WARM_METAL_LIST")
            .map(std::fs::read_to_string).transpose()?;
        let scope = metal_plan::parse(label, subset.as_deref()).map_err(anyhow::Error::msg)?;
        // Keep the first description per key. Do not mix D3D library state
        // or the D3D list of completed jobs with this private Metal cache.
        let mut unique = BTreeMap::new();
        let mut no_key = 0usize;
        for &job in &jobs {
            match prepare(job) {
                Ok(p) => { unique.entry(p.key()).or_insert(job); }
                Err(why) => { no_key += 1; skip(why); }
            }
        }
        let count = unique.len();
        let list = metal_plan::select(&scope, unique, pipeline::wanted_early)
            .map_err(anyhow::Error::msg)?;
        println!("PREP BEGIN v=1 scope={label} records={} no_key={no_key} unique={count} requested={}", jobs.len(), list.len());
        let next = AtomicUsize::new(0);
        let done = AtomicUsize::new(0);
        std::thread::scope(|s| {
            for _ in 0..threads.clamp(1, 16).min(list.len()) {
                s.spawn(|| {
                    while let Some((key, job)) = list.get(next.fetch_add(1, Ordering::Relaxed)) {
                        let outcome = prepare(*job).and_then(|p| {
                            if p.key() != *key {
                                return Err("pipeline description changed".to_owned());
                            }
                            p.make_metal_archive_entry()
                        });
                        match outcome {
                            Ok(()) => {
                                println!("PREP RESOLVED {key}");
                                done.fetch_add(1, Ordering::Relaxed);
                            }
                            Err(why) => {
                                println!("PREP REFUSED {key}");
                                skip(why);
                            }
                        }
                    }
                });
            }
        });
        let (hits, misses) = winmac_gpu::shader_cache::counts();
        println!("PREP CACHE v=1 hits={hits} misses={misses}");
        let (ok, dirty, pending) = pipeline::finish_metal_archive()
            .ok_or_else(||anyhow::anyhow!("no active Metal archive"))?;
        for (why, n) in lock(&skipped).iter() {
            println!("  {n:>7}  skipped: {why}");
        }
        let made = done.into_inner();
        println!("PREP END v=1 made={made} failed={} ok={ok} dirty={dirty} pending={pending}", list.len() - made);
        anyhow::ensure!(ok == 1 && pending == 0 && made > 0, "archive not confirmed");
        return Ok(());
    }
    let lines: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let todo: Mutex<Vec<(bool, Job)>> = Mutex::new(Vec::new());
    let listed = AtomicUsize::new(0);
    each(&jobs, threads, |job| match prepare(job) {
        Ok(p) if keys_only.is_some() => {
            lock(&lines).push(format!("{}\t{job:?}\t{}", p.key(), p.describe()))
        }
        Ok(p) if pipeline::prebuilt(&p.key()) => drop(listed.fetch_add(1, Ordering::Relaxed)),
        Ok(p) => lock(&todo).push((!pipeline::wanted_early(&p.key()), job)),
        Err(why) => {
            if keys_only.is_some() {
                lock(&lines).push(format!("-\t{job:?}\t{}\t{why}", shaders_of(job)));
            }
            skip(why);
        }
    });
    let listed = listed.into_inner();
    if let Some(file) = keys_only {
        std::fs::write(file, lock(&lines).join("\n"))?;
    }
    let mut todo = todo.into_inner().unwrap_or_else(|e| e.into_inner());
    todo.sort_by_key(|&(later, _)| later);
    let todo: Vec<Job> = todo.into_iter().map(|(_, job)| job).collect();

    let next = AtomicUsize::new(0);
    let (made0, loaded0) = pipeline::pipeline_counts();
    let counts = || {
        let (made, loaded) = pipeline::pipeline_counts();
        (made - made0, loaded - loaded0)
    };
    std::thread::scope(|s| {
        let workers: Vec<_> = (0..threads.min(todo.len()))
            .map(|_| {
                s.spawn(|| {
                    while let Some(&job) = todo.get(next.fetch_add(1, Ordering::Relaxed)) {
                        if let Err(why) = prepare(job).and_then(|p| p.make()) {
                            skip(why);
                        }
                    }
                })
            })
            .collect();
        let (n, what) = (todo.len(), "pipelines to make");
        crate::translate::report(pack_path, n, what, &next, started, &workers, || {
            let (made, loaded) = counts();
            format!("; {made} made, {loaded} found in the library")
        });
    });
    pipeline::save_pipeline_cache();
    let (made, loaded) = counts();
    println!(
        "pipelines    {} from the pack, {:.1} s: {made} made, {} already in the library",
        jobs.len(),
        started.elapsed().as_secs_f64(),
        listed + loaded as usize,
    );
    for (why, n) in lock(&skipped).iter() {
        println!("  {n:>7}  skipped: {why}");
    }
    Ok(())
}

/// What a shader hands on, by the system values in its output signature:
/// how many targets a pixel shader writes, and whether a vertex or mesh
/// shader cuts its triangles at a plane.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
struct Outputs {
    targets: usize,
    clips: bool,
}

impl Outputs {
    fn of(container: &[u8]) -> Outputs {
        let container = Container::parse(container).ok();
        let Some(part) = container.as_ref().and_then(|c| c.part(FourCC::OSG1)) else {
            return Outputs::default();
        };
        let word = |at: usize| {
            let b = part.data.get(at..at + 4)?;
            Some(u32::from_le_bytes(b.try_into().ok()?))
        };
        // 32 bytes an element, the fourth word its system value.
        let values: Vec<u32> = (0..word(0).unwrap_or(0) as usize)
            .map_while(|i| word(8 + 32 * i + 12))
            .collect();
        Outputs {
            targets: values.iter().filter(|&&v| v == 64).count(),
            clips: values.contains(&2),
        }
    }
}

/// Runs `f` on every job, on `threads` threads.
fn each(jobs: &[Job], threads: usize, f: impl Fn(Job) + Sync) {
    let next = AtomicUsize::new(0);
    std::thread::scope(|s| {
        for _ in 0..threads.min(jobs.len()) {
            s.spawn(|| {
                while let Some(&job) = jobs.get(next.fetch_add(1, Ordering::Relaxed)) {
                    f(job);
                }
            });
        }
    });
}

/// The hash instructions each native program of a container starts with.
fn program_ids(bytes: &[u8]) -> Vec<([u8; 24], HwStage)> {
    let Ok(c) = Container::parse(bytes) else {
        return Vec::new();
    };
    let Some(part) = c.part(FourCC::DXIL).or(c.part(FourCC::ACCC)) else {
        return Vec::new();
    };
    native_programs(part.data)
        .map(|programs| {
            (programs.iter())
                .filter_map(|p| Some((shaderpack::program_id(&p.code)?, p.stage)))
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_output_signature_says_what_a_shader_hands_on() {
        // Elements of 32 bytes behind a count, with these system values.
        let signature = |values: &[u32]| {
            let mut s: Vec<u8> = [values.len() as u32, 8].map(u32::to_le_bytes).concat();
            for value in values {
                let mut element = [0u8; 32];
                element[12..16].copy_from_slice(&value.to_le_bytes());
                s.extend(element);
            }
            s
        };
        let of = |s: &[u8]| {
            let o = Outputs::of(&winmac_shader::dxbc::build(&[(FourCC::OSG1, s)]));
            (o.targets, o.clips)
        };
        // Two targets and a depth; a position and a plane to cut at.
        let pixel = signature(&[64, 76, 64]);
        assert_eq!(of(&pixel), (2, false));
        assert_eq!(of(&signature(&[0, 1, 2])), (0, true));
        assert_eq!(of(&signature(&[0, 1])), (0, false));
        // Cut short, without a signature, no container.
        assert_eq!(of(&pixel[..50]), (1, false));
        assert_eq!(of(&[]), (0, false));
        let none = Outputs::default();
        assert_eq!(Outputs::of(&winmac_shader::dxbc::build(&[])), none);
        assert_eq!(Outputs::of(b"no container"), none);
    }
}
