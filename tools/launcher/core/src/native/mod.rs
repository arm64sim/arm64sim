//! arm64sim: a simulator process on an arm64 host, seen from outside it. On x86-64, libarm64jit runs the simulator's
//! code and answers lldb (its gdb stub) and the profiler (its sampler) from inside each process. On an arm64 host the
//! code runs natively, as an ordinary Linux process under Darling, so `x86sim debug` and `x86sim profile` reach it
//! from here: [`gdbstub`] with ptrace, [`sampler`] with perf events. Both serve the files and sockets debug.rs and
//! profile.rs already use (docs/ARM64.md, "arm64jit parity"), so nothing above them knows the difference.
//!
//! This module: the process's memory (/proc/<pid>/mem), its threads with their ids in Darling's pid namespace, and its
//! image list. That list is the one a Mac's debugger reads: Darling's own dyld (macOS's, built from Apple's source)
//! owns `dyld_all_image_infos`, and dyld_sim adds the simulator's images to it, dyld_sim itself first.

pub mod gdbstub;
pub mod sampler;

use crate::macho::{self, FileImage};
use std::fs::File;
use std::os::unix::fs::FileExt;
use std::path::PathBuf;

pub const MH_MAGIC_64: u32 = 0xfeed_facf;
pub const MH_EXECUTE: u32 = 2;
pub const MH_DYLINKER: u32 = 7;

/// The process: its Linux pid and its memory
pub struct Target {
    pub pid: i32,
    mem: File,
}

impl Target {
    pub fn open(pid: i32) -> std::io::Result<Target> {
        let mem = std::fs::OpenOptions::new().read(true).write(true).open(format!("/proc/{pid}/mem")).or_else(|_| File::open(format!("/proc/{pid}/mem")))?;
        Ok(Target { pid, mem })
    }

    /// Up to `buf.len()` bytes at `addr`: as many as are readable from the start (a page at a time past a failure)
    pub fn read(&self, addr: u64, buf: &mut [u8]) -> usize {
        if let Ok(n) = self.mem.read_at(buf, addr) {
            if n == buf.len() {
                return n;
            }
        }
        let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) } as u64;
        let mut got = 0;
        while got < buf.len() {
            let a = addr + got as u64;
            let page_end = ((a / page + 1) * page).min(addr + buf.len() as u64);
            match self.mem.read_at(&mut buf[got..(page_end - addr) as usize], a) {
                Ok(n) if n > 0 => got += n,
                _ => break,
            }
        }
        got
    }

    pub fn read_vec(&self, addr: u64, len: usize) -> Vec<u8> {
        let mut v = vec![0; len];
        let n = self.read(addr, &mut v);
        v.truncate(n);
        v
    }

    pub fn u32(&self, addr: u64) -> Option<u32> {
        let mut b = [0; 4];
        (self.read(addr, &mut b) == 4).then(|| u32::from_le_bytes(b))
    }

    pub fn u64(&self, addr: u64) -> Option<u64> {
        let mut b = [0; 8];
        (self.read(addr, &mut b) == 8).then(|| u64::from_le_bytes(b))
    }

    pub fn cstr(&self, addr: u64) -> String {
        let b = self.read_vec(addr, 1024);
        let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
        String::from_utf8_lossy(&b[..end]).into_owned()
    }

    /// Writes through /proc/<pid>/mem: read-only code pages too (the kernel copies the page and keeps its protection)
    pub fn write(&self, addr: u64, data: &[u8]) -> bool {
        self.mem.write_at(data, addr).is_ok_and(|n| n == data.len())
    }
}

/// The process's threads: (Linux tid, tid in Darling's pid namespace), sorted by the latter
pub fn threads(pid: i32) -> Vec<(i32, i32)> {
    let mut v: Vec<(i32, i32)> = std::fs::read_dir(format!("/proc/{pid}/task"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().to_str()?.parse::<i32>().ok())
        .map(|t| (t, crate::simctl::nspid(t as u32).map_or(t, |n| n as i32)))
        .collect();
    v.sort_by_key(|t| t.1);
    v
}

/// A thread's name: its comm (pthread_setname_np sets it)
pub fn thread_name(pid: i32, tid: i32) -> String {
    std::fs::read_to_string(format!("/proc/{pid}/task/{tid}/comm")).map(|s| s.trim_end().to_string()).unwrap_or_default()
}

/// One line of /proc/<pid>/maps
pub struct Mapping {
    pub lo: u64,
    pub hi: u64,
    pub perms: String,
    pub offset: u64,
    pub path: String,
}

pub fn maps(pid: i32) -> Vec<Mapping> {
    let text = std::fs::read_to_string(format!("/proc/{pid}/maps")).unwrap_or_default();
    text.lines()
        .filter_map(|l| {
            let mut f = l.splitn(6, ' ');
            let (range, perms, off) = (f.next()?, f.next()?, f.next()?);
            let (_dev, _inode) = (f.next()?, f.next()?);
            let path = f.next().unwrap_or("").trim_start().to_string();
            let (lo, hi) = range.split_once('-')?;
            Some(Mapping { lo: u64::from_str_radix(lo, 16).ok()?, hi: u64::from_str_radix(hi, 16).ok()?, perms: perms.into(), offset: u64::from_str_radix(off, 16).ok()?, path })
        })
        .collect()
}

/// Darling's dyld in the process: where it is, its `dyld_all_image_infos` and the function dyld calls on every change
/// to the image list (the debugger's breakpoint goes there)
pub struct Dyld {
    pub header: u64,
    pub all_image_infos: u64,
    pub notifier: Option<u64>,
}

/// Finds Darling's dyld (the file mapped at offset 0 whose path ends in /usr/lib/dyld) and reads its symbols from the
/// file: before dyld has run, the struct's pointers are not fixed up yet
pub fn dyld(pid: i32) -> Option<Dyld> {
    let m = maps(pid).into_iter().find(|m| m.offset == 0 && m.path.ends_with("/usr/lib/dyld"))?;
    // the path is the process's own (its container's mounts): opened through its root
    let file = std::fs::read(format!("/proc/{pid}/root{}", m.path)).or_else(|_| std::fs::read(PathBuf::from(&m.path))).ok()?;
    let img = FileImage::parse(&file)?;
    let text = img.header.segments.iter().find(|s| s.name == "__TEXT")?.vmaddr;
    let slide = m.lo.wrapping_sub(text);
    let all = img.header.sections.iter().find(|s| s.name == "__all_image_info")?.addr.wrapping_add(slide);
    let notifier = crate::profile::symbols(&img.header, &img, slide).into_iter().find_map(|(a, n)| n.filter(|n| n.contains("gdb_image_notifier")).map(|_| a));
    Some(Dyld { header: m.lo, all_image_infos: all, notifier })
}

/// One loaded image: its mach header and its path as the process sees it
pub struct Image {
    pub header: u64,
    pub path: String,
}

/// The images in `dyld_all_image_infos` (version, infoArrayCount, infoArray of {header, path, mtime})
pub fn images(t: &Target, all_image_infos: u64) -> Vec<Image> {
    let (Some(count), Some(arr)) = (t.u32(all_image_infos + 4), t.u64(all_image_infos + 8)) else { return vec![] };
    if arr == 0 || count == 0 || count > 100_000 {
        return vec![];
    }
    let raw = t.read_vec(arr, count as usize * 24);
    raw.as_chunks::<24>().0.iter().map(|e| Image { header: macho::u64le(e, 0), path: t.cstr(macho::u64le(e, 8)) }).filter(|i| i.header != 0).collect()
}

/// The main executable's mach header among `imgs` (the image of type MH_EXECUTE)
pub fn main_image<'a>(t: &Target, imgs: &'a [Image]) -> Option<&'a Image> {
    imgs.iter().find(|i| t.u32(i.header) == Some(MH_MAGIC_64) && t.u32(i.header + 12) == Some(MH_EXECUTE))
}

/// The load commands of the image at `mh` in memory: (cmd, its bytes)
pub fn load_commands(t: &Target, mh: u64) -> Vec<(u32, Vec<u8>)> {
    let (Some(MH_MAGIC_64), Some(ncmds), Some(size)) = (t.u32(mh), t.u32(mh + 16), t.u32(mh + 20)) else { return vec![] };
    let raw = t.read_vec(mh + 32, size.min(1 << 20) as usize);
    let mut v = vec![];
    let mut p = 0usize;
    for _ in 0..ncmds {
        let (Some(cmd), Some(len)) = (macho::le32(&raw, p), macho::le32(&raw, p + 4)) else { break };
        if len < 8 || p + len as usize > raw.len() {
            break;
        }
        v.push((cmd, raw[p..p + len as usize].to_vec()));
        p += len as usize;
    }
    v
}

/// The platform in LC_BUILD_VERSION of the image at `mh` (7 iOS, 8 tvOS, 9 watchOS, 12 visionOS simulator)
pub fn platform(t: &Target, mh: u64) -> Option<u32> {
    load_commands(t, mh).into_iter().find(|c| c.0 == 0x32).and_then(|c| macho::le32(&c.1, 8))
}

/// The entry point of the image at `mh`: LC_MAIN's offset, or LC_UNIXTHREAD's pc (ARM_THREAD_STATE64) slid
pub fn entry(t: &Target, mh: u64) -> Option<u64> {
    let cmds = load_commands(t, mh);
    let text = cmds.iter().find(|c| c.0 == 0x19 && c.1.get(8..14) == Some(b"__TEXT")).and_then(|c| macho::le64(&c.1, 24))?;
    for (cmd, b) in &cmds {
        match *cmd {
            0x8000_0028 => return macho::le64(b, 8).map(|off| mh + off),
            0x5 if macho::le32(b, 8) == Some(6) => return macho::le64(b, 16 + 32 * 8).map(|pc| pc.wrapping_add(mh.wrapping_sub(text))),
            _ => {}
        }
    }
    None
}
