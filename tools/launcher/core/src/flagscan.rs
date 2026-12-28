//! Tests only: what libarm64jit takes Apple's code for in the ranges of `no_flags_returned` (linux/arm64jit/jit.cpp).
//! There a compare before a ret that follows a branch does not store the guest's flags (swift_retain's early return has
//! no use for them). Right only while no caller reads flags that a function returned from behind a branch. Dart's
//! identity stub returns such flags, but it is an app's code; `flags_returned` looks for one in Apple's.
//! Not looked at: calls through a register, and our stub dylibs (libarm64jit writes them when a process starts).
use crate::dyldcache::Cache;
use crate::macho::{function_entries, u32le, u64le, AddrSpace, FileImage, Header};
use std::collections::BTreeMap;
use std::path::Path;

/// An image's code ranges and the functions that begin in them
struct Image {
    ranges: Vec<(u64, u64)>,
    entries: Vec<u64>,
}

impl Image {
    fn new(h: &Header, mem: &dyn AddrSpace) -> Image {
        Image { ranges: h.code_ranges(), entries: function_entries(h, mem) }
    }
}

struct Code<'a> {
    lo: u64,
    bytes: &'a [u8],
    image: usize,
    /// of each instruction: a function begins here; what may come of NZCV from here on (READ to LOST)
    entry: Vec<bool>,
    ahead: Vec<u8>,
}

// What may come of NZCV from an instruction on. Each has two bits: the lower half of a byte is for a function that did not
// restore its frame before (ldp x29, x30), the upper half for one that did. The ret of that one returns no flags: there the
// translator goes by the procedure call standard, in any code.
/// NZCV is read before it is written
const READ: u8 = 0x11;
/// A ret is reached with NZCV as it is here
const KEPT: u8 = 0x22;
/// The same over a conditional branch: the translator does not store such flags
const OVER: u8 = 0x44;
/// A ret is reached with flags that were set on the way and that the translator does not store
const LOST: u8 = 0x88;
const NOT_RESTORED: u8 = 0x0f;

struct Text<'a> {
    code: Vec<Code<'a>>,
}

impl Text<'_> {
    fn find(&self, pc: u64) -> Option<(usize, usize)> {
        let c = self.code.partition_point(|c| c.lo <= pc).checked_sub(1)?;
        let k = ((pc - self.code[c].lo) / 4) as usize;
        (k < self.code[c].ahead.len()).then_some((c, k))
    }
    fn at(&self, pc: u64) -> Option<u32> {
        self.find(pc).map(|(c, k)| u32le(self.code[c].bytes, 4 * k))
    }
    /// From a branch or call to `pc` on. Code that isn't there may do anything but read them
    fn ahead(&self, pc: u64) -> u8 {
        self.find(pc).map_or(KEPT | OVER | LOST, |(c, k)| (self.code[c].ahead[k] & NOT_RESTORED) * 0x11)
    }
}

/// Writes all of NZCV: adds/subs, ands/bics, fcmp, msr nzcv, fjcvtzs
fn sets(i: u32) -> bool {
    i & 0x3f80_0000 == 0x3100_0000
        || i & 0x3f20_0000 == 0x2b00_0000
        || i & 0x3fe0_0000 == 0x2b20_0000
        || i & 0x7f80_0000 == 0x7200_0000
        || i & 0x7f00_0000 == 0x6a00_0000
        || i & 0xff20_fc07 == 0x1e20_2000
        || i & 0xffff_ffe0 == 0xd51b_4200
        || i & 0xffff_fc00 == 0x1e7e_0000
}
/// Reads it and writes it: ccmp, adcs/sbcs, fccmp
fn reads_and_sets(i: u32) -> bool {
    i & 0x3fe0_0000 == 0x3a40_0000 || i & 0x3fe0_fc00 == 0x3a00_0000 || i & 0xff20_0c00 == 0x1e20_0400
}
/// Reads it: those, b.cond, csel, adc/sbc, fcsel, mrs nzcv
fn reads(i: u32) -> bool {
    reads_and_sets(i)
        || is_bcond(i)
        || i & 0x1fe0_0000 == 0x1a80_0000
        || i & 0x1fe0_fc00 == 0x1a00_0000
        || i & 0xff20_0c00 == 0x1e20_0c00
        || i & 0xffff_ffe0 == 0xd53b_4200
}
fn is_bcond(i: u32) -> bool {
    i & 0xff00_0000 == 0x5400_0000
}
/// cbz/cbnz, tbz/tbnz
fn is_cb(i: u32) -> bool {
    i & 0x7c00_0000 == 0x3400_0000
}
fn is_b(i: u32) -> bool {
    i & 0xfc00_0000 == 0x1400_0000
}
fn is_bl(i: u32) -> bool {
    i & 0xfc00_0000 == 0x9400_0000
}
fn is_ret(i: u32) -> bool {
    i & 0xffff_fc1f == 0xd65f_0000 || i & 0xffff_fbff == 0xd65f_0bff
}
fn is_br(i: u32) -> bool {
    i & 0xffff_fc1f == 0xd61f_0000
}
fn is_blr(i: u32) -> bool {
    i & 0xffff_fc1f == 0xd63f_0000
}
/// svc, brk; udf and what is no code (or SVE, which no simulator has)
fn ends(i: u32) -> bool {
    i & 0xff00_0000 == 0xd400_0000 || i >> 25 & 15 < 4
}
fn target(pc: u64, i: u32) -> u64 {
    let words = |field: u32, bits: u32| ((field << (32 - bits)) as i32 >> (32 - bits)) as i64;
    let w = match i {
        _ if is_b(i) || is_bl(i) => words(i, 26),
        _ if i & 0x7e00_0000 == 0x3600_0000 => words(i >> 5, 14),
        _ => words(i >> 5, 19),
    };
    pc.wrapping_add_signed(w * 4)
}

/// Where the stub of an import goes: adrp x16, page; ldr x16, [x16, #offset] (or add x16, x16, #offset); br x16
fn import(text: &Text, mem: &dyn AddrSpace, br: u64) -> Option<u64> {
    let (adrp, second) = (text.at(br - 8)?, text.at(br - 4)?);
    if text.at(br)? != 0xd61f_0200 || adrp & 0x9f00_001f != 0x9000_0010 {
        return None;
    }
    let pages = (((adrp >> 5 & 0x7_ffff) << 2 | adrp >> 29 & 3) << 11) as i32 >> 11;
    let page = ((br - 8) & !0xfff).wrapping_add_signed(pages as i64 * 4096);
    let offset = (second >> 10 & 0xfff) as u64;
    let to = match second & 0xffc0_03ff {
        0x9100_0210 => page + offset,
        0xf940_0210 => u64le(mem.read(page + offset * 8, 8)?, 0),
        _ => return None,
    };
    text.find(to).map(|_| to)
}

/// What may come of NZCV from the instruction at `pc` on. `next`: from the one behind it on; `returns`: a call comes back.
fn step(text: &Text, mem: &dyn AddrSpace, pc: u64, i: u32, returns: bool, next: u8) -> u8 {
    let read = if reads(i) { READ } else { 0 };
    if is_ret(i) {
        KEPT & NOT_RESTORED
    } else if is_br(i) {
        import(text, mem, pc).map_or(KEPT | OVER | LOST, |to| text.ahead(to))
    } else if is_b(i) {
        text.ahead(target(pc, i))
    } else if is_bcond(i) || is_cb(i) {
        let both = next | text.ahead(target(pc, i));
        read | both | (both & KEPT) << 1 // OVER
    } else if is_bl(i) {
        let of = text.ahead(target(pc, i));
        let next = if returns { next } else { 0 };
        let kept = if of & KEPT != 0 { next } else { 0 };
        let lost = if of & LOST != 0 { (next & KEPT) << 2 } else { 0 }; // LOST: what the called function returned
        of & READ | kept | lost | next & LOST
    } else if is_blr(i) {
        next & !READ // what it calls may leave the flags alone
    } else if i & 0xffe0_001f == 0xd400_0001 {
        next & LOST // svc
    } else if ends(i) {
        0
    } else if sets(i) || reads_and_sets(i) {
        read | (next & OVER) << 1 | next & LOST
    } else if i & 0x7e40_7fff == 0x2840_7bfd {
        (next >> 4) * 0x11 // ldp x29, x30
    } else {
        read | next
    }
}

/// A line for every function that a caller reads such flags from, and how many calls were looked at.
fn flags_returned(mem: &dyn AddrSpace, images: &[Image]) -> (Vec<String>, usize) {
    let mut text = Text { code: vec![] };
    for (image, i) in images.iter().enumerate() {
        for &(lo, hi) in &i.ranges {
            let n = (hi - lo) as usize / 4;
            let Some(bytes) = mem.read(lo, 4 * n) else { continue };
            let mut entry = vec![false; n];
            for &e in i.entries.iter().filter(|&&e| e >= lo && e < lo + 4 * n as u64) {
                entry[(e - lo) as usize / 4] = true;
            }
            text.code.push(Code { lo, bytes, image, entry, ahead: vec![0; n] });
        }
    }
    text.code.sort_by_key(|c| c.lo);
    let mut changed = true;
    while changed {
        changed = false;
        for c in 0..text.code.len() {
            let mut next = 0; // ahead[k + 1]
            for k in (0..text.code[c].ahead.len()).rev() {
                let (code, pc) = (&text.code[c], text.code[c].lo + 4 * k as u64);
                let i = u32le(code.bytes, 4 * k);
                // the next function begins behind a call: it doesn't come back
                let returns = !code.entry.get(k + 1).is_some_and(|&e| e);
                next = step(&text, mem, pc, i, returns, next);
                changed |= next != text.code[c].ahead[k];
                text.code[c].ahead[k] = next;
            }
        }
    }
    let mut calls = 0;
    let mut callers: BTreeMap<u64, Vec<u64>> = BTreeMap::new();
    for c in &text.code {
        for k in 0..c.ahead.len().saturating_sub(1) {
            let (pc, i) = (c.lo + 4 * k as u64, u32le(c.bytes, 4 * k));
            // tables in the code (libsystem_m has some) look like calls of other images: real ones go through stubs
            if is_bl(i) && text.find(target(pc, i)).is_some_and(|(t, _)| text.code[t].image == c.image) {
                calls += 1;
                if c.ahead[k + 1] & READ & NOT_RESTORED != 0 && text.ahead(target(pc, i)) & LOST != 0 {
                    callers.entry(target(pc, i)).or_default().push(pc);
                }
            }
        }
    }
    let line = |(callee, from): (u64, Vec<u64>)| format!("{callee:#x}: NZCV read after {} calls, the first {:#x}", from.len(), from[0]);
    (callers.into_iter().map(line).collect(), calls)
}

struct Words(Vec<u8>);
impl AddrSpace for Words {
    fn read(&self, addr: u64, len: usize) -> Option<&[u8]> {
        self.0.get(addr as usize..addr as usize + len)
    }
}

#[test]
fn a_caller_that_reads_the_flags_of_an_early_return_is_found() {
    let scan = |code: &[&[u32]]| {
        let bytes: Vec<u8> = code.concat().iter().flat_map(|w| w.to_le_bytes()).collect();
        let image = Image { ranges: vec![(0, bytes.len() as u64)], entries: vec![] };
        flags_returned(&Words(bytes), &[image]).0
    };
    let caller = &[0x9400_0004, 0x5400_0040, 0xd503_201f, 0xd65f_03c0]; // bl f; b.eq +8; nop; ret
    let identity = &[0xeb01_001f, 0x5400_0041, 0xeb03_005f, 0xd65f_03c0]; // Dart's: cmp x0, x1; b.ne +8; cmp x2, x3; ret
    let found = ["0x10: NZCV read after 1 calls, the first 0x0"];
    assert_eq!(scan(&[caller, identity]), found);
    // through a function that calls it: mov x9, x30; bl +12; mov x30, x9; ret
    assert_eq!(scan(&[caller, &[0xaa1e_03e9, 0x9400_0003, 0xaa09_03fe, 0xd65f_03c0], identity]), found);
    // read behind another call, which leaves the flags alone: bl f; bl +28; b.eq +4; ret; f; nop; ret
    assert_eq!(scan(&[&[0x9400_0004, 0x9400_0007, 0x5400_0020, 0xd65f_03c0], identity, &[0xd503_201f, 0xd65f_03c0]]), found);
    // an outlined compare, which the translator keeps: cmp x0, x1; ret
    assert!(scan(&[caller, &[0xeb01_001f, 0xd65f_03c0]]).is_empty());
    // the flags are the caller's own: cbz x0, +8; nop; ret
    assert!(scan(&[caller, &[0xb400_0040, 0xd503_201f, 0xd65f_03c0]]).is_empty());
    // a function by the procedure call standard: cmp x0, x1; b.ne +8; nop; ldp x29, x30, [sp], #16; ret
    assert!(scan(&[caller, &[0xeb01_001f, 0x5400_0041, 0xd503_201f, 0xa8c1_7bfd, 0xd65f_03c0]]).is_empty());
}

/// When a new runtime comes out: X86SIM_ROOT=<installation> cargo test --release -p x86sim-core --lib no_apple_function
/// -- --ignored --nocapture (the dyld cache and dyld_sim of every runtime there; two to three minutes each)
#[test]
#[ignore]
fn no_apple_function_returns_flags_from_behind_a_branch() {
    let mut found = 0;
    let mut check = |of: &Path, mem: &dyn AddrSpace, images: &[Image]| {
        let (lines, calls) = flags_returned(mem, images);
        println!("{}: {calls} calls, {} found {lines:#?}", of.display(), lines.len());
        assert!(calls > 1000);
        found += lines.len();
    };
    let runtimes = crate::host::runtimes();
    for r in runtimes.iter().filter(|r| r.present) {
        let cache = Cache::open(&r.root).unwrap();
        let image = |i| Some(Image::new(&cache.header(i)?, &cache));
        let images: Vec<Image> = cache.images.iter().filter_map(image).collect();
        check(&Cache::cache_dir(&r.root), &cache, &images);
        let path = r.root.join("usr/lib/dyld_sim");
        let bytes = std::fs::read(&path).unwrap();
        let dyld = FileImage::parse(&bytes).unwrap();
        check(&path, &dyld, &[Image::new(&dyld.header, &dyld)]);
    }
    assert!(!runtimes.is_empty() && found == 0);
}
