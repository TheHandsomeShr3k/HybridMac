// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
// Part of `bind`'s tests: what the title's calls on a list take, and that a list records the same by two ways.

/// The title's calls on one list, through the list's own table.
struct Calls {
    list: This,
    table: *const usize,
}

impl Calls {
    fn new() -> Calls {
        let list = crate::list::for_test();
        // The slots below are an older title's; tests of the device may have switched lists to the newer ones' order.
        let newer = crate::list::has_newer_table(list);
        // SAFETY: one of our lists; its first field is its table, of 160 methods.
        let own: &[usize; 160] = unsafe { &**list.cast::<*const [usize; 160]>() };
        let table: &'static [usize; 160] = Box::leak(Box::new(std::array::from_fn(|slot| own[if newer { crate::list::newer_slot(slot).min(159) } else { slot }])));
        Calls { list, table: table.as_ptr() }
    }

    /// The method in `slot`, whose type the caller names.
    #[inline(always)]
    fn method<F: Copy>(&self, slot: usize) -> F {
        // SAFETY: a table of 160 methods; the types below are those of `metal::table`.
        unsafe { std::mem::transmute_copy(&*self.table.add(slot)) }
    }

    fn close(&self) {
        assert_eq!(self.method::<extern "system" fn(This) -> i32>(9)(self.list), 0);
    }

    fn reset(&self) {
        assert_eq!(self.method::<extern "system" fn(This, This, This) -> i32>(10)(self.list, std::ptr::null(), std::ptr::null()), 0);
    }

    #[inline(always)]
    fn pipeline(&self, p: This) {
        self.method::<extern "system" fn(This, This)>(25)(self.list, p);
    }

    fn topology(&self, topology: u32) {
        self.method::<extern "system" fn(This, u32)>(20)(self.list, topology);
    }

    fn heap(&self, heap: This) {
        self.method::<extern "system" fn(This, u32, *const This)>(32)(self.list, 1, &heap);
    }

    #[inline(always)]
    fn table(&self, compute: bool, slot: u32, handle: u64) {
        self.method::<extern "system" fn(This, u32, u64)>(if compute { 35 } else { 36 })(self.list, slot, handle);
    }

    #[inline(always)]
    fn constants(&self, compute: bool, slot: u32, values: &[u32], offset: u32) {
        self.method::<extern "system" fn(This, u32, u32, *const u32, u32)>(if compute { 39 } else { 40 })(self.list, slot, values.len() as u32, values.as_ptr(), offset);
    }

    #[inline(always)]
    fn view(&self, compute: bool, slot: u32, address: u64) {
        self.method::<extern "system" fn(This, u32, u64)>(if compute { 41 } else { 42 })(self.list, slot, address);
    }

    fn viewports(&self, all: &[[f32; 6]]) {
        self.method::<extern "system" fn(This, u32, *const [f32; 6])>(21)(self.list, all.len() as u32, all.as_ptr());
    }

    fn scissors(&self, all: &[[i32; 4]]) {
        self.method::<extern "system" fn(This, u32, *const [i32; 4])>(22)(self.list, all.len() as u32, all.as_ptr());
    }

    fn blend(&self, factor: [f32; 4]) {
        self.method::<extern "system" fn(This, *const [f32; 4])>(23)(self.list, &factor);
    }

    fn stencil(&self, reference: u32) {
        self.method::<extern "system" fn(This, u32)>(24)(self.list, reference);
    }

    fn targets(&self, colors: &[u64], depth: Option<u64>) {
        self.method::<extern "system" fn(This, u32, *const u64, i32, *const u64)>(50)(
            self.list,
            colors.len() as u32,
            colors.as_ptr(),
            0,
            depth.as_ref().map_or(std::ptr::null(), std::ptr::from_ref),
        );
    }

    #[inline(always)]
    fn indirect(&self, signature: This, max: u32, records: (This, u64), count: (This, u64)) {
        self.method::<extern "system" fn(This, This, u32, This, u64, This, u64)>(59)(self.list, signature, max, records.0, records.1, count.0, count.1);
    }

    fn dispatch(&self, x: u32) {
        self.method::<extern "system" fn(This, u32, u32, u32)>(14)(self.list, x, 1, 1);
    }

    /// Enhanced barriers of `textures` and one buffer, an own slot of a newer list's table.
    fn barriers(&self, textures: &[This]) {
        let mut records = vec![[0u8; 64]; textures.len()];
        for (r, &t) in records.iter_mut().zip(textures) {
            r[16..20].copy_from_slice(&2u32.to_le_bytes());
            r[20..24].copy_from_slice(&6u32.to_le_bytes());
            r[24..32].copy_from_slice(&(t as usize).to_le_bytes());
            r[32..36].copy_from_slice(&u32::MAX.to_le_bytes());
        }
        let group = BarrierGroup { kind: GROUP_TEXTURE, count: textures.len() as u32, records: records.as_ptr().cast() };
        barrier_groups(self.list, 1, std::ptr::from_ref(&group).cast());
    }
}

/// What the bank's calls name.
struct Bank {
    world: World,
    heap: This,
    /// Pipelines with mesh and pixel programs, and compute ones.
    draws: Vec<This>,
    computes: Vec<This>,
    /// A buffer of records and counts.
    records: This,
    mesh: This,
    dispatch: This,
    /// Handles of render target and depth views, and the textures they show.
    colors: Vec<u64>,
    depths: Vec<u64>,
    textures: Vec<This>,
}

/// A stage of a common make: `words` user words, two of them tables, then a run of constants, and with six or more a root view
/// read through the heap; one or two root constant buffers, `slots` slots.
fn typical(kind: &'static str, words: u32, slots: u32) -> Arc<Shader> {
    let mut host = bare();
    let word = |index, slot, root, dword| UserData { index, slot, root, dword };
    host.user_data = vec![word(0, 0, RootType::Table, 0), word(1, 1, RootType::Table, 0)];
    for k in 2..words.min(4) {
        host.user_data.push(word(k, 2, RootType::Constants, k - 2));
    }
    if words >= 6 {
        host.user_data.extend([word(4, 5, RootType::Descriptor, ROOT_VIEW_OFFSET), word(5, 5, RootType::Descriptor, ROOT_SRV_VIEW)]);
    }
    host.root_cbvs = if words >= 6 { vec![3, 4] } else { vec![3] };
    host.root_srvs = vec![VIEW_STRIDES];
    (host.memory, host.memory_writes, host.view_addresses) = (true, true, true);
    let used = (0..slots).map(|n| named((n % 2) as u8, n / 2 * 8)).collect();
    Shader::for_test(kind, Translated { host, packed: None, used, format: false })
}

impl Bank {
    fn new() -> Bank {
        let mut world = World::new();
        let heap = crate::descriptor::heap_for_test(SLOTS);
        let (start, _, step, twin) = crate::descriptor::heap(heap).metal_span().expect("a Metal twin");
        assert_eq!(step, 32);
        (world.heap, world.twin) = (start, twin);
        let draws = (0..32u64)
            .map(|k| {
                let stages = vec![(typical("mesh", 6, 6), Visibility::Mesh), (typical("pixel", 3, 6), Visibility::Pixel)];
                let mut p = MetalPipeline::for_test(false, stages, vec![0x55_0000_0100 + k, 0x66_0000_0200 + k]);
                (p.mesh, p.handle, p.depth, p.threads) = (true, 0x7000 + k * 16, 0x9000 + k % 4 * 16, [32, 1, 1]);
                // Made for the four targets the bank draws into.
                let four = std::array::from_fn(|i| if i < 4 { crate::metal::format::pixel(28) } else { 0 });
                let blend = crate::metal::blend_word(false, [1, 0, 0], [1, 0, 0], 15);
                p.targets = crate::pipeline::targets::Made::new(&four, &[blend; 8]);
                crate::pipeline::for_test(p)
            })
            .collect();
        let computes = (0..32u64)
            .map(|k| {
                let mut p = MetalPipeline::for_test(true, vec![(typical("compute", 4, 6), Visibility::All)], vec![0x77_0000_0100 + k]);
                (p.handle, p.threads) = (0x8000 + k * 16, [8, 8, 1]);
                crate::pipeline::for_test(p)
            })
            .collect();
        let records = crate::resource::test_buffer(1 << 20);
        let (base, len) = crate::resource::buffer_bytes(records).expect("a buffer");
        crate::metal::memory::wrap(base as usize, len as usize);
        let textures: Vec<This> = (0..12).map(|k| crate::resource::test_texture_for(256, 256, if k < 8 { 28 } else { 40 }, 0, if k < 8 { 1 } else { 2 })).collect();
        let views = memory(16 * 128);
        let at = |k: usize| views + k as u64 * 128;
        for (k, &t) in textures.iter().enumerate() {
            if k < 8 { crate::descriptor::create_rtv(std::ptr::null(), t, std::ptr::null(), at(k)) } else { crate::descriptor::create_dsv(std::ptr::null(), t, std::ptr::null(), at(k)) }
        }
        Bank {
            world,
            heap,
            draws,
            computes,
            records,
            mesh: crate::signature::for_test(10, 12),
            dispatch: crate::signature::for_test(2, 12),
            colors: (0..8).map(at).collect(),
            depths: (8..12).map(at).collect(),
            textures,
        }
    }

    /// An address in the title's memory that is wrapped, 256 bytes aligned.
    fn near(&self, rng: &mut Rng) -> u64 {
        self.world.title + rng.below(3) * BLOCK + (rng.below(BLOCK - 0x2_0000) & !255)
    }

    /// New records in the eight slots from `first` on, copied there as the title does: as bytes.
    fn eight(&self, rng: &mut Rng, first: u64) {
        let mut own = [[0u8; 32]; 8];
        for record in &mut own {
            let va = self.near(rng);
            crate::descriptor::create_cbv(std::ptr::null(), &[va as u32, (va >> 32) as u32, 256, 0], record.as_mut_ptr() as u64);
        }
        // SAFETY: eight slots of the bank's heap.
        unsafe { std::ptr::copy_nonoverlapping(own.as_ptr().cast::<u8>(), (self.world.heap + first * 32) as *mut u8, 256) };
    }

    /// Starts a list as the title does.
    fn begin(&self, c: &Calls) {
        c.heap(self.heap);
        c.topology(4);
        c.targets(&self.colors[..4], Some(self.depths[0]));
        c.viewports(&[[0.0, 0.0, 256.0, 256.0, 0.0, 1.0]]);
        c.scissors(&[[0, 0, 256, 256]]);
    }

    /// All root parameters of the bank's stages.
    fn roots(&self, c: &Calls, rng: &mut Rng) {
        for compute in [false, true] {
            c.table(compute, 0, self.world.heap);
            c.table(compute, 1, self.world.heap + 256);
            c.constants(compute, 2, &[1, 2, 3, 4], 0);
            for slot in 3..6 {
                c.view(compute, slot, self.near(rng));
            }
        }
    }
}

/// Instructions a call, counted from outside between the lines it prints (it is quiet a moment behind each): `--ignored
/// --nocapture`. `BANK_ONLY=NAME,...`: only those.
#[test]
#[ignore = "a measurement"]
fn what_a_call_takes() {
    if crate::metal::metal().is_none() {
        return;
    }
    let bank = Bank::new();
    let c = Calls::new();
    let rng = &mut Rng(77);
    let world = &bank.world;
    // Where commands read their records and counts.
    let records: Vec<(This, u64)> = (0..4096).map(|_| (bank.records, rng.below(1 << 15) * 16)).collect();
    let none = (std::ptr::null(), 0u64);
    let near: Vec<u64> = (0..4096).map(|_| bank.near(rng)).collect();
    let quiet = std::time::Duration::from_millis(250);
    let only = std::env::var("BANK_ONLY").unwrap_or_default();
    // `n` calls of `f` in lists of 1,000 commands.
    let count = |name: &str, n: usize, warm: usize, f: &mut dyn FnMut(usize)| {
        if !only.is_empty() && !only.split(',').any(|o| name.contains(o)) {
            return;
        }
        for k in 0..warm {
            f(k);
        }
        println!("COUNT start;{name}");
        std::thread::sleep(quiet);
        for k in warm..warm + n {
            f(k);
        }
        println!("COUNT end;{n}");
        std::thread::sleep(quiet);
    };
    // Eight slots a table pair, all made by draws before.
    let tables = u64::from(SLOTS) / 16;
    for t in 0..tables {
        bank.eight(rng, t * 16);
        bank.eight(rng, t * 16 + 8);
    }
    // Commands a list (`BANK_LIST`).
    let list: usize = std::env::var("BANK_LIST").ok().and_then(|n| n.parse().ok()).unwrap_or(1000);
    let command = |k: usize, compute: bool| {
        let (max, count) = if k % 4 == 0 { (16, records[(k * 7 + 1) % 4096]) } else { (1, none) };
        c.indirect(if compute { bank.dispatch } else { bank.mesh }, max, records[k % 4096], count);
    };
    let again = |rng: &mut Rng, compute: bool| {
        c.close();
        c.reset();
        bank.begin(&c);
        c.pipeline(if compute { bank.computes[0] } else { bank.draws[0] });
        bank.roots(&c, rng);
    };
    again(rng, false);
    count("an empty list: begin, end", 20_000, 200, &mut |_| again(&mut Rng(1), false));
    for compute in [false, true] {
        let (what, pipelines) = if compute { ("compute", &bank.computes) } else { ("draw", &bank.draws) };
        let go = |name: &str, n: usize, warm: usize, set: &mut dyn FnMut(usize)| {
            count(&format!("{what}: {name}"), n, warm, &mut |k| {
                if k % list == 0 {
                    again(&mut Rng(1), compute);
                }
                set(k);
                command(k, compute);
            });
        };
        go("all the same", 200_000, 4000, &mut |_| {});
        go("another pipeline", 200_000, 4000, &mut |k| c.pipeline(pipelines[k % 32]));
        let table = |k: usize| {
            let t = k as u64 * 5 % tables;
            c.table(compute, 0, world.heap + t * 512);
            c.table(compute, 1, world.heap + t * 512 + 256);
        };
        go("other tables, slots made", 200_000, 4000, &mut |k| table(k));
        go("another view", 200_000, 4000, &mut |k| c.view(compute, 3, near[k % 4096]));
        go("another view read through the heap", 200_000, 4000, &mut |k| c.view(compute, 5, near[k % 4096]));
        go("other constants", 200_000, 4000, &mut |k| c.constants(compute, 2, &[k as u32, 2, 3, 4], 0));
        go("all other, slots made", 200_000, 4000, &mut |k| {
            c.pipeline(pipelines[k % 32]);
            table(k);
            c.view(compute, 3, near[k % 4096]);
            c.view(compute, 5, near[k * 3 % 4096]);
            c.constants(compute, 2, &[k as u32, 2, 3, 4], 0);
        });
        let r = &mut Rng(3);
        go("all other, 8 new slots", 100_000, 4000, &mut |k| {
            let t = k as u64 * 5 % tables;
            bank.eight(r, t * 16);
            c.pipeline(pipelines[k % 32]);
            table(k);
            c.view(compute, 3, near[k % 4096]);
            c.view(compute, 5, near[k * 3 % 4096]);
            c.constants(compute, 2, &[k as u32, 2, 3, 4], 0);
        });
    }
    count("direct dispatch, all the same", 200_000, 4000, &mut |k| {
        if k % list == 0 {
            again(&mut Rng(1), true);
        }
        c.dispatch(1 + k as u32 % 3);
    });
    let one = [bank.textures[0]];
    count("a barrier, then a dispatch", 200_000, 4000, &mut |k| {
        if k % list == 0 {
            again(&mut Rng(1), true);
        }
        c.barriers(&one);
        c.dispatch(1 + k as u32 % 3);
    });
    count("other targets, then a draw", 100_000, 2000, &mut |k| {
        if k % list == 0 {
            again(&mut Rng(1), false);
        }
        c.targets(&bank.colors[k % 2 * 4..][..4], Some(bank.depths[k % 2]));
        command(k, false);
    });
    again(rng, false);
    count("set a pipeline", 2_000_000, 100, &mut |k| c.pipeline(bank.draws[k % 32]));
    count("set a table", 2_000_000, 100, &mut |k| c.table(false, 0, world.heap + k as u64 % 64 * 32));
    count("set a view", 2_000_000, 100, &mut |k| c.view(false, 3, near[k % 4096]));
    count("set 4 constants", 2_000_000, 100, &mut |k| c.constants(false, 2, &[k as u32, 2, 3, 4], 0));
    count("set a viewport", 1_000_000, 100, &mut |k| c.viewports(&[[k as f32, 0.0, 256.0, 256.0, 0.0, 1.0]]));
    count("set targets (4 and depth)", 500_000, 100, &mut |k| c.targets(&bank.colors[k % 2 * 4..][..4], Some(bank.depths[k % 2])));
    count("the empty loop", 2_000_000, 100, &mut |k| {
        std::hint::black_box(k);
    });
    // Views the title makes: a constant buffer, a buffer and a texture in memory it placed, one copied.
    let own = memory(u64::from(SLOTS) * 32);
    let slot = |k: usize| own + (k as u64 * 7 % u64::from(SLOTS)) * 32;
    count("write 8 new slots", 200_000, 100, &mut |k| bank.eight(&mut Rng(k as u64), k as u64 * 5 % tables * 16));
    count("make a view: constants", 1_000_000, 100, &mut |k| {
        let va = near[k % 4096];
        crate::descriptor::create_cbv(std::ptr::null(), &[va as u32, (va >> 32) as u32, 256, 0], slot(k));
    });
    let mut buffer = [0u32; 14];
    (buffer[0], buffer[4], buffer[6], buffer[7], buffer[9], buffer[11]) = (1, 1 << 24, 1, 1 | 1 << 16, 1, 1);
    count("make a view: a buffer", 1_000_000, 100, &mut |k| {
        let va = near[k % 4096];
        let mut desc = [0u32; 16];
        (desc[0], desc[1], desc[2], desc[6], desc[8], desc[10], desc[11]) = (39, 1, 0x1688, 256 + k as u32 % 7 * 64, 1, va as u32, (va >> 32) as u32);
        crate::descriptor::create_placed_srv(std::ptr::null(), &buffer, &desc, slot(k));
    });
    let mut texture = [0u32; 14];
    (texture[0], texture[4], texture[6], texture[7], texture[8], texture[9]) = (3, 64, 64, 1 | 3 << 16, 28, 1);
    count("make a view: a texture", 1_000_000, 100, &mut |k| {
        let va = near[k % 4096] & !0xffff;
        let mut desc = [0u32; 16];
        (desc[0], desc[1], desc[2], desc[5], desc[10], desc[11]) = (28, 4, 0x1688, 3, va as u32, (va >> 32) as u32);
        crate::descriptor::create_placed_srv(std::ptr::null(), &texture, &desc, slot(k));
    });
    count("copy a view", 1_000_000, 100, &mut |k| crate::descriptor::copy_simple(std::ptr::null(), 1, slot(k), slot(k + 1), 0));
}

/// One thing the title does to its list.
enum Step {
    Pipeline(This),
    Root(bool, u32, Root),
    Targets(Vec<u64>, Option<u64>),
    Viewports(Vec<[f32; 6]>),
    Scissors(Vec<[i32; 4]>),
    Blend([f32; 4]),
    Stencil(u32),
    Indirect(bool, u32, (This, u64), (This, u64)),
    Dispatch(u32),
    Barriers(Vec<This>),
    /// New records in eight slots from this one on, of constants at these addresses.
    Eight(u64, [u64; 8]),
    Cut,
}

impl Bank {
    fn does(&self, c: &Calls, step: &Step) {
        match step {
            Step::Pipeline(p) => c.pipeline(*p),
            Step::Root(_, _, Root::None) => {}
            Step::Root(compute, slot, Root::Table(handle)) => c.table(*compute, *slot, *handle),
            Step::Root(compute, slot, Root::Constants(v)) => c.constants(*compute, *slot, v, 0),
            Step::Root(compute, slot, Root::View(va)) => c.view(*compute, *slot, *va),
            Step::Targets(colors, depth) => c.targets(colors, *depth),
            Step::Viewports(v) => c.viewports(v),
            Step::Scissors(v) => c.scissors(v),
            Step::Blend(f) => c.blend(*f),
            Step::Stencil(r) => c.stencil(*r),
            Step::Indirect(compute, max, records, count) => c.indirect(if *compute { self.dispatch } else { self.mesh }, *max, *records, *count),
            Step::Dispatch(x) => c.dispatch(*x),
            Step::Barriers(t) => c.barriers(t),
            Step::Eight(first, at) => {
                let mut own = [[0u8; 32]; 8];
                for (record, &va) in own.iter_mut().zip(at) {
                    crate::descriptor::create_cbv(std::ptr::null(), &[va as u32, (va >> 32) as u32, 256, 0], record.as_mut_ptr() as u64);
                }
                // SAFETY: eight slots of the bank's heap.
                unsafe { std::ptr::copy_nonoverlapping(own.as_ptr().cast::<u8>(), (self.world.heap + first * 32) as *mut u8, 256) };
            }
            Step::Cut => {
                c.close();
                c.reset();
                self.begin(c);
            }
        }
    }

    /// A step the title could take next.
    fn step(&self, rng: &mut Rng, pipelines: &[Vec<This>; 2]) -> Step {
        let world = &self.world;
        let texture = |rng: &mut Rng| self.textures[rng.below(self.textures.len() as u64) as usize];
        match rng.below(40) {
            0..=4 => {
                let kind = usize::from(rng.below(3) == 0);
                Step::Pipeline(rng.of(&pipelines[kind]))
            }
            5..=14 => {
                let slot = rng.below(20) as u32;
                let root = match rng.below(4) {
                    // Those of a few addresses, as the title's: many draws read the same constants.
                    0 | 1 => Root::View(world.title + 0x100 * rng.below(12) + 0x3_0000 * rng.below(3)),
                    _ => world.root(rng),
                };
                Step::Root(rng.below(3) == 0, slot, root)
            }
            15 => {
                let first = rng.below(5) as usize;
                let n = rng.below(5) as usize;
                let colors = (0..n).map(|k| if rng.below(8) == 0 { 0 } else { self.colors[(first + k) % 8] }).collect();
                Step::Targets(colors, (rng.below(3) > 0).then(|| rng.of(&self.depths)))
            }
            16 => Step::Viewports((0..1 + rng.below(2)).map(|k| [0.0, k as f32, 64.0 * (1 + rng.below(4)) as f32, 256.0, 0.0, 1.0]).collect()),
            17 => Step::Scissors((0..1 + rng.below(2)).map(|_| [0, 0, 64 * (1 + rng.below(4)) as i32, 256]).collect()),
            18 => Step::Blend([rng.below(2) as f32; 4]),
            19 => Step::Stencil(rng.below(3) as u32),
            20 => Step::Dispatch(1 + rng.below(3) as u32),
            21 | 22 => Step::Barriers((0..1 + rng.below(2)).map(|_| texture(rng)).collect()),
            23..=25 => Step::Eight(rng.below(u64::from(SLOTS) / 8) * 8, std::array::from_fn(|_| self.near(rng))),
            26 if rng.below(4) == 0 => Step::Cut,
            _ => {
                let count = if rng.below(4) == 0 { (self.records, 0x8_0000 + rng.below(1 << 12) * 4) } else { (std::ptr::null(), 0) };
                Step::Indirect(rng.below(4) == 0, 1 + rng.below(3) as u32, (self.records, rng.below(1 << 14) * 16), count)
            }
        }
    }
}

/// All a list's segments hold for the queue.
fn held(list: This) -> Vec<(Vec<u64>, Vec<u128>, Vec<(usize, usize)>, usize, Vec<(u64, u64, crate::metal::stream::Fix)>, [usize; 2], bool, Vec<Handle>, [bool; 2], u64)> {
    segments(list)
        .iter()
        .map(|s| {
            let (mut words, bytes, patches, commands, fixups, last, barrier) = s.stream.all_for_test();
            // A closed stream names its argument bytes by where they are: by their place in them, all from one start.
            let start = patches.first().map(|&(word, unit)| words[word] - unit as u64 * 16);
            for &(word, unit) in &patches {
                assert_eq!(Some(words[word] - unit as u64 * 16), start, "an argument address of another stream");
                words[word] = unit as u64;
            }
            (words, bytes, patches, commands, fixups, last, barrier, s.pins.handles(), [s.pins.had_miss, s.pins.own_miss], s.move_epoch)
        })
        .collect()
}

/// A list recorded with `WINMAC_DRAW_LEAN=1` holds what the one recorded without it does, word by word: commands, argument
/// bytes, addresses to look up again and wraps held, while the title's buffers and memory come and go between the calls.
/// `LEAN_ROUNDS`: how many lists. Alone in its process: it unmaps memory, which waits for all that other tests have the GPU
/// do, and on a device without a card that never ends.
#[test]
#[ignore = "alone in its process: `a_lean_list_is_the_list --ignored --test-threads=1`"]
fn a_lean_list_is_the_list_recorded_before() {
    if crate::metal::metal().is_none() {
        return;
    }
    let bank = Bank::new();
    let world = &bank.world;
    let rng = &mut Rng(2026);
    let mut pipelines = [bank.draws.clone(), bank.computes.clone()];
    for k in 0..96u64 {
        let compute = k % 3 == 0;
        let mut stages = vec![(Shader::for_test(if compute { "compute" } else { "mesh" }, stage(rng)), if compute { Visibility::All } else { Visibility::Mesh })];
        if !compute && k % 4 > 0 {
            stages.push((Shader::for_test("pixel", stage(rng)), Visibility::Pixel));
        }
        let mut p = MetalPipeline::for_test(compute, stages, vec![0x55_0000_1100 + k, 0x66_0000_1200 + k]);
        (p.mesh, p.handle, p.depth, p.threads) = (!compute, 0xa000 + k * 16, 0xc000 + k % 4 * 16, [32, 1, 1]);
        pipelines[usize::from(compute)].push(crate::pipeline::for_test(p));
    }
    // (`LEAN_CONTROL=1`: the way before three times over, to see what the comparison itself makes of it.)
    let control = std::env::var_os("LEAN_CONTROL").is_some();
    let lists = [lean::Lean::Off, lean::Lean::On, lean::Lean::Check, lean::Lean::On].map(|mode| (Calls::new(), if control { lean::Lean::Off } else { mode }));
    // The last one changes sides between its calls, as with `WINMAC_DRAW_LEAN_WECHSEL`.
    let turns = |rng: &mut Rng, k: usize, mode: lean::Lean| if k == 3 && rng.below(3) == 0 { lean::Lean::Off } else { mode };
    let mut other_pins = [0u32; 3];
    let rounds = std::env::var("LEAN_ROUNDS").ok().and_then(|n| n.parse().ok()).unwrap_or(1500);
    let (mut commands, mut fixups, mut segments_n, mut moves, mut buffers_n) = (0, 0, 0, 0, 0);
    let mut buffers: Vec<(usize, u64)> = Vec::new();
    let mut extra = [false; 3];
    let wrong = lean::wrong();
    way(true, || {
        for round in 0..rounds {
            for (c, _) in &lists {
                c.close();
                c.reset();
                bank.begin(c);
            }
            for _ in 0..40 + rng.below(80) {
                match rng.below(60) {
                    // A title buffer comes or goes: what an address's innermost buffer is changes.
                    0 | 1 => {
                        if buffers.len() > 20 || (buffers.len() > 4 && rng.below(2) == 0) {
                            let (id, start) = buffers.swap_remove(rng.below(buffers.len() as u64) as usize);
                            crate::shadow::unregister(id, start);
                        } else {
                            let id = 0x7ab0_0000_0000 + buffers_n;
                            let start = world.title + 0x1_0000 * rng.below(12);
                            crate::shadow::register(id, start, 0x100 << rng.below(12));
                            buffers.push((id, start));
                        }
                        buffers_n += 1;
                        continue;
                    }
                    // Memory of the title's is mapped or goes.
                    2 => {
                        let b = rng.below(3);
                        let at = (world.title + (4 * b + 3) * BLOCK) as usize;
                        let there = extra[b as usize];
                        extra[b as usize] = !there;
                        if there {
                            crate::metal::memory::unwrap(at, BLOCK as usize);
                        } else {
                            crate::metal::memory::wrap(at, BLOCK as usize);
                        }
                        moves += 1;
                        continue;
                    }
                    _ => {}
                }
                let step = match rng.below(24) {
                    // A root view in memory that comes and goes.
                    0 => Step::Root(rng.below(3) == 0, rng.below(20) as u32, Root::View(world.title + (4 * rng.below(3) + 3) * BLOCK + 0x100 * rng.below(4))),
                    _ => bank.step(rng, &pipelines),
                };
                // Each list first now and then: what a thread keeps is found by another way each time.
                let from = rng.below(4) as usize;
                for k in 0..4 {
                    let (c, mode) = &lists[(from + k) % 4];
                    lean::FORCED.set(Some(turns(rng, (from + k) % 4, *mode)));
                    match step {
                        // Memory all lists share.
                        Step::Eight(..) if k > 0 => {}
                        // Each list makes the slots its command names, and holds what they show.
                        Step::Indirect(..) | Step::Dispatch(_) => {
                            world.twin.forget_slots_for_test();
                            bank.does(c, &step);
                        }
                        _ => bank.does(c, &step),
                    }
                }
            }
            for (c, mode) in &lists {
                lean::FORCED.set(Some(*mode));
                c.close();
            }
            let [old, new, both, turning] = [0, 1, 2, 3].map(|k| held(lists[k].0.list));
            assert_eq!([old.len(); 3], [new.len(), both.len(), turning.len()], "round {round}: other segments");
            for (s, a) in old.iter().enumerate() {
                for (w, (what, x)) in [("lean", &new[s]), ("check", &both[s]), ("turning", &turning[s])].into_iter().enumerate() {
                    assert_eq!(a.0, x.0, "round {round}, segment {s}, {what}: other words");
                    assert_eq!(a.1, x.1, "round {round}, segment {s}, {what}: other argument bytes");
                    assert_eq!((&a.2, a.3, &a.5, a.6), (&x.2, x.3, &x.5, x.6), "round {round}, segment {s}, {what}: other places");
                    assert_eq!(a.4, x.4, "round {round}, segment {s}, {what}: other addresses to look up");
                    assert_eq!((a.8, a.9), (x.8, x.9), "round {round}, segment {s}, {what}: other misses");
                    if a.7 != x.7 {
                        let n = &mut other_pins[w];
                        *n += 1;
                        if *n <= 5 {
                        let only = |a: &[Handle], b: &[Handle]| -> Vec<_> { a.iter().filter(|h| !b.contains(h)).map(|&h| (h, crate::metal::memory::where_for_test(h).iter().map(|w| (w.0.wrapping_sub(world.title as usize) as i64 / 0x1000, w.1 / 0x1000, w.2)).collect::<Vec<_>>())).collect() };
                        println!("OTHER PINS round {round}, segment {s}, {what}: only before {:?}, only now {:?}", only(&a.7, &x.7), only(&x.7, &a.7));
                        }
                    }
                }
                (commands, fixups, segments_n) = (commands + a.3, fixups + a.4.len(), segments_n + 1);
            }
        }
    });
    lean::FORCED.set(None);
    println!("other pins: {other_pins:?} segments (lean, check, turning) against the way before{}", if control { " (control: all by the way before)" } else { "" });
    assert_eq!(lean::wrong(), wrong, "the check found a difference");
    let n = lean::totals();
    println!("{rounds} rounds, {segments_n} segments, {commands} commands, {fixups} addresses, {moves} changes of memory, {buffers_n} of buffers; the pass stood {} times, was looked at {} times; root views kept {}, looked up {}; looked at again {}", n[0], n[1], n[2], n[3], n[5]);
    assert!(control || rounds < 1000 || (commands > 50_000 && n[0] > 10_000 && n[2] > 10_000 && n[1] > 5_000 && moves > 500));
}
