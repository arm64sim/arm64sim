//! LaunchServices' database (lsd's var/db/lsd/*.csstore) with a device's paths rewritten, so that a copied device keeps
//! it (crate::repath). Without it lsd registers every app of the system again at the copy's first boot: about 45 CPU
//! seconds, and most of the time to the home screen.
//!
//! The file is CoreServicesStore's format 2, all of it little-endian u32s unless said (read in that framework's code,
//! checked against databases lsd wrote on iOS 26.5 and 27.2, tvOS 27.2 and watchOS 27.2):
//!   - header, 0x64 bytes: "bdsl", u16 version, u16 checksum, generation, size, bytes in use, then the catalog: a table
//!     whose units are the other tables;
//!   - unit: id / 4 (low 30 bits), length, data, the next one 4-byte aligned;
//!   - table: a unit with its name (48 bytes), its last id and the offset of its map, a hash table of (id, unit offset);
//!     "<string>" also has the offset of its cache, a hash table of (string id, retain count) by the string's bytes;
//!   - hash table: its number of buckets, each bucket's (length, offset), and the buckets' entries of two u32s.
//!
//! A path is a string, an alias (its text) or in a property list. lsd finds a string by its hash, so a changed one also
//! changes its bucket. What does not fit in its place goes to the end, as CoreServicesStore itself does it.
use memchr::memmem;
use std::ops::Range;

/// An offset that points nowhere
const NONE: usize = u32::MAX as usize;
const CATALOG: usize = 0x14;
const HEADER: usize = 0x64;

struct Store(Vec<u8>);

/// `b`'s paths of the device `old` made `new`'s (both absolute, with the slash at the end). `edit` rewrites one unit's
/// data that has such a path. None for anything not understood or not certain (the caller has lsd build it again):
/// lsd takes a database that names another device's containers, and then runs this one's apps in them.
pub fn rewrite(mut b: Vec<u8>, old: &str, new: &str, edit: &dyn Fn(&[u8]) -> Option<Vec<u8>>) -> Option<Vec<u8>> {
    // the device's folder: found also where the path before it is written in another way
    let folder = |p: &str| p.trim_end_matches('/').rsplit('/').next().map(|n| format!("/{n}"));
    let (old_dir, new_dir) = (folder(old)?, folder(new)?);
    let names = |d: &[u8], dir: &str| find(d, &format!("{dir}/")).is_some() || d.ends_with(dir.as_bytes());
    // (other than ASCII could be decomposed or percent-encoded; a database with both devices is no plain copy)
    let plain = old.is_ascii() && new.is_ascii() && !names(&b, &new_dir);
    let size = at(&b, 0xc)?;
    if !plain || !b.starts_with(b"bdsl\x02\0") || size < HEADER || size > b.len() || b[6..8] != checksum(&b[..size]).to_le_bytes() {
        return None;
    }
    b.truncate(size);
    let mut s = Store(b);
    for t in s.pairs(s.map(CATALOG)?)? {
        let Some((_, table)) = s.entry(t)? else { continue };
        let strings = s.unit(table)?.1.get(..9)? == b"<string>\0";
        for slot in s.pairs(s.map(table)?)? {
            let Some((id, unit)) = s.entry(slot)? else { continue };
            let (own, data) = s.unit(unit)?;
            if own != id {
                return None;
            }
            if find(data, &old_dir).is_none() {
                continue;
            }
            let (was, now) = (hash(data), edit(data)?);
            if names(&now, &old_dir) {
                return None;
            }
            s.put(slot, unit, &now)?;
            if strings {
                s.rehash(at(&s.0, table + 0x50)?, id, was, hash(&now))?;
            }
        }
    }
    // what is left is in units lsd has freed
    while let Some(r) = find(&s.0, old) {
        s.0[r].fill(0);
    }
    if names(&s.0, &old_dir) {
        return None;
    }
    let sum = checksum(&s.0);
    s.0[6..8].copy_from_slice(&sum.to_le_bytes());
    // whole pages of the guest, as lsd writes it
    s.0.resize(s.0.len().next_multiple_of(0x4000), 0);
    Some(s.0)
}

/// Where `b` has `path`: as it is, or in UTF-16, as a binary property list has the strings with other than ASCII in them
/// (what is in an app called Çizim.app)
pub fn find(b: &[u8], path: &str) -> Option<Range<usize>> {
    let place = |p: &[u8]| memmem::find(b, p).map(|i| i..i + p.len());
    place(path.as_bytes()).or_else(|| place(&path.encode_utf16().flat_map(u16::to_be_bytes).collect::<Vec<u8>>()))
}

fn at(b: &[u8], i: usize) -> Option<usize> {
    Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?) as usize)
}

/// zlib's crc32 from CoreServicesStore's own start value over what follows the header, 16 bits of it; 0 to 2 are
/// states of their own (no checksum), so a sum that small gets the high bits
fn checksum(b: &[u8]) -> u16 {
    let mut h = crc32fast::Hasher::new_with_initial(0x6e79_7267);
    h.update(&b[HEADER..]);
    match h.finalize() as u16 {
        c @ 0..=2 => c | 0xe000,
        c => c,
    }
}

/// The string cache's hash: of all bytes, or of a long string's first and last 64
fn hash(s: &[u8]) -> usize {
    let n = s.len();
    let (head, tail) = if n > 128 { (&s[..64], &s[n - 64..]) } else { (s, &s[..0]) };
    let h = head.iter().chain(tail).fold(n as u32, |h, &c| h.wrapping_mul(17).wrapping_add(c.into()));
    ((h << (n & 7)).wrapping_add(h) & 0xffff) as usize
}

impl Store {
    fn set(&mut self, i: usize, v: usize) {
        self.0[i..i + 4].copy_from_slice(&(v as u32).to_le_bytes());
    }

    /// The bytes in use, after `more` came and `less` went
    fn used(&mut self, more: usize, less: usize) -> Option<()> {
        let n = (at(&self.0, 0x10)? + more).checked_sub(less)?;
        self.set(0x10, n);
        Some(())
    }

    /// `b` at the end, 4-byte aligned; its offset
    fn push(&mut self, b: &[u8]) -> Option<usize> {
        let i = self.0.len();
        self.0.extend_from_slice(b);
        self.0.resize((i + b.len()).next_multiple_of(4), 0);
        let size = self.0.len();
        self.set(0xc, size);
        (i % 4 == 0 && size < NONE).then_some(i)
    }

    /// The id and the data of the unit at `i`
    fn unit(&self, i: usize) -> Option<(usize, &[u8])> {
        let (id, len) = (at(&self.0, i)?, at(&self.0, i + 4)?);
        Some(((id & 0x3fff_ffff) << 2, self.0.get(i + 8..)?.get(..len)?))
    }

    /// The offset of the map of the table at `t`
    fn map(&self, t: usize) -> Option<usize> {
        at(&self.0, t + 0x4c)
    }

    /// Where the entries of the bucket at `b` are
    fn bucket(&self, b: usize) -> Option<Range<usize>> {
        let (n, i) = (at(&self.0, b)?, at(&self.0, b + 4)?);
        (i + 8 * n <= self.0.len()).then_some(i..i + 8 * n)
    }

    /// The offset of the bucket of `hash` in the hash table at `t`
    fn find(&self, t: usize, hash: usize) -> Option<usize> {
        let n = at(&self.0, t)?;
        (0x10..=0x2000).contains(&n).then_some(t + 4 + 8 * (hash % n))
    }

    /// Where every entry of the hash table at `t` is (none: a table without units has no map)
    fn pairs(&self, t: usize) -> Option<Vec<usize>> {
        let mut out = vec![];
        if t != NONE {
            self.find(t, 0)?;
            for b in 0..at(&self.0, t)? {
                out.extend(self.bucket(t + 4 + 8 * b)?.step_by(8));
            }
        }
        Some(out)
    }

    /// The id and unit offset of a map's entry; Some(None): a free one
    fn entry(&self, i: usize) -> Option<Option<(usize, usize)>> {
        let (id, unit) = (at(&self.0, i)?, at(&self.0, i + 4)?);
        Some((id != 0 && unit != NONE).then_some((id, unit)))
    }

    /// The unit at `i` (its map's entry at `slot`) with the data `new`
    fn put(&mut self, slot: usize, i: usize, new: &[u8]) -> Option<()> {
        let len = at(&self.0, i + 4)?;
        let room = |n: usize| n.next_multiple_of(4);
        if new.len() > len {
            let unit = [&self.0[i..i + 4], &(new.len() as u32).to_le_bytes(), new].concat();
            self.0[i + 8..i + 8 + len].fill(0);
            let to = self.push(&unit)?;
            self.set(slot + 4, to);
        } else {
            self.set(i + 4, new.len());
            self.0[i + 8..i + 8 + new.len()].copy_from_slice(new);
            self.0[i + 8 + new.len()..i + 8 + len].fill(0);
        }
        self.used(room(new.len()), room(len))
    }

    /// The string `id` in the bucket of its hash `now` of the cache at `t`, and no longer in that of `was`
    fn rehash(&mut self, t: usize, id: usize, was: usize, now: usize) -> Option<()> {
        let from = self.bucket(self.find(t, was)?)?.step_by(8).find(|&e| at(&self.0, e) == Some(id))?;
        let count = at(&self.0, from + 4)?;
        self.0[from..from + 8].fill(0);
        let b = self.find(t, now)?;
        let r = self.bucket(b)?;
        let free = r.clone().step_by(8).find(|&e| at(&self.0, e) == Some(0) || at(&self.0, e + 4) == Some(0));
        let to = match free {
            Some(e) => e,
            None => {
                // eight more entries, as CoreServicesStore grows a bucket
                let i = self.push(&[&self.0[r.clone()], &[0; 64]].concat())?;
                self.set(b, r.len() / 8 + 8);
                self.set(b + 4, i);
                self.used(64, 0)?;
                i + r.len()
            }
        };
        self.set(to, id);
        self.set(to + 4, count);
        Some(())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    const TEXT: &str = "/V/var/dev-ab/data/Containers/Data/Application/A";

    /// A hash table of (key, value, hash) with 16 buckets, all full
    fn table(s: &mut Store, entries: &[(usize, usize, usize)]) -> usize {
        let buckets: Vec<Vec<_>> = (0..16).map(|b| entries.iter().filter(|e| e.2 % 16 == b).collect()).collect();
        let t = s.push(&[0; 4 + 8 * 16]).unwrap();
        s.set(t, 16);
        for (b, own) in buckets.iter().enumerate() {
            let bytes: Vec<u8> = own.iter().flat_map(|e| [e.0 as u32, e.1 as u32]).flat_map(u32::to_le_bytes).collect();
            let at = s.push(&bytes).unwrap();
            s.set(t + 4 + 8 * b, own.len());
            s.set(t + 8 + 8 * b, at);
        }
        t
    }

    fn unit(s: &mut Store, id: usize, data: &[u8]) -> (usize, usize, usize) {
        let at = s.push(&[&(id as u32 >> 2 | 1 << 30).to_le_bytes(), &(data.len() as u32).to_le_bytes(), data].concat()).unwrap();
        (id, at, id >> 2)
    }

    /// A database as CoreServicesStore lays it out, with these strings (ids 4, 8, ...) and property lists
    pub(crate) fn db(strings: &[&[u8]], plists: &[&[u8]]) -> Vec<u8> {
        let mut s = Store(vec![0; HEADER]);
        s.0[..6].copy_from_slice(b"bdsl\x02\0");
        let mut tables = vec![];
        for (id, name, units) in [(4, "<string>", strings), (8, "PropertyList", plists)] {
            let at: Vec<_> = units.iter().enumerate().map(|(i, u)| unit(&mut s, 4 * (i + 1), u)).collect();
            let cached: Vec<_> = units.iter().enumerate().map(|(i, u)| (4 * (i + 1), 0x101, hash(u))).collect();
            let (map, cache) = (table(&mut s, &at), table(&mut s, &cached));
            let t = unit(&mut s, id, &[name.as_bytes(), &[0; 0x4c][name.len()..]].concat());
            s.set(t.1 + 0x4c, map);
            s.set(t.1 + 0x50, cache);
            tables.push(t);
        }
        let map = table(&mut s, &tables);
        s.set(CATALOG + 0x4c, map);
        let size = s.0.len();
        s.set(0x10, size);
        let sum = checksum(&s.0);
        s.0[6..8].copy_from_slice(&sum.to_le_bytes());
        s.0
    }

    /// A database's strings and property lists. Its checksum is right and every string is found by its hash, once
    pub(crate) fn read(b: &[u8]) -> [Vec<Vec<u8>>; 2] {
        let s = Store(b[..at(b, 0xc).unwrap()].to_vec());
        assert_eq!(b[6..8], checksum(&s.0).to_le_bytes());
        let mut out = [vec![], vec![]];
        for t in s.pairs(s.map(CATALOG).unwrap()).unwrap() {
            let (id, table) = s.entry(t).unwrap().unwrap();
            let mut units: Vec<_> = s.pairs(s.map(table).unwrap()).unwrap().into_iter().map(|e| s.entry(e).unwrap().unwrap()).collect();
            units.sort();
            out[id / 4 - 1] = units.iter().map(|u| s.unit(u.1).unwrap().1.to_vec()).collect();
            if id == 4 {
                let cache = at(&s.0, table + 0x50).unwrap();
                for (id, u) in &units {
                    let bucket = s.bucket(s.find(cache, hash(s.unit(*u).unwrap().1)).unwrap()).unwrap();
                    assert_eq!(bucket.step_by(8).filter(|&e| at(&s.0, e) == Some(*id) && at(&s.0, e + 4) == Some(0x101)).count(), 1);
                    assert_eq!(s.pairs(cache).unwrap().into_iter().filter(|&e| at(&s.0, e) == Some(*id)).count(), 1);
                }
            }
        }
        out
    }

    fn text(new: &str) -> impl Fn(&[u8]) -> Option<Vec<u8>> + '_ {
        move |d| Some(std::str::from_utf8(d).ok()?.replace("/V/var/dev-ab/", new).into_bytes())
    }

    /// Values of databases lsd wrote (iOS 27.2): a string's bucket is its hash modulo the buckets
    #[test]
    fn hashes_and_sums_are_core_services_stores() {
        assert_eq!(hash(b"/System/Library/CoreServices/SpringBoard.app"), 32121);
        assert_eq!(hash(b"com.apple.springboard"), 56205);
        assert_eq!(hash(&[[b'x'; 100], [b'y'; 100]].concat()), 46608);
        assert_eq!(hash(b""), 0);
        assert_eq!(checksum(&[&[0; HEADER][..], b"LaunchServices"].concat()), 0x7dfe);
    }

    #[test]
    fn rewrites_paths_of_any_length() {
        let long = format!("{TEXT}/{}", "x".repeat(200));
        let old = [TEXT, "com.example.app", &long, "/V/var/dev-abc/data"];
        let b = db(&old.map(str::as_bytes), &[b"a list", TEXT.as_bytes()]);
        for new in ["/V/var/dev-cd/", "/V/var/dev-1/", "/V/var/dev-a-much-longer-name/"] {
            let r = rewrite(b.clone(), "/V/var/dev-ab/", new, &text(new)).unwrap();
            let [strings, plists] = read(&r);
            assert_eq!(strings, old.map(|s| s.replace("/V/var/dev-ab/", new).into_bytes()));
            assert_eq!(plists, [b"a list".to_vec(), TEXT.replace("/V/var/dev-ab/", new).into_bytes()]);
            assert!(memmem::find(&r, b"/dev-ab/").is_none());
            // and back again: a clone of a clone
            let back = rewrite(r, new, "/V/var/dev-ab/", &|d| Some(std::str::from_utf8(d).ok()?.replace(new, "/V/var/dev-ab/").into_bytes())).unwrap();
            assert_eq!(read(&back), read(&b));
        }
    }

    /// A path in UTF-16 (a property list's string with other than ASCII): in use, and in a unit lsd has freed
    #[test]
    fn finds_paths_in_utf16() {
        let wide = |dev: &str| format!("{dev}data/Çizim.app").encode_utf16().flat_map(u16::to_be_bytes).collect::<Vec<u8>>();
        let (old, new) = ("/V/var/dev-ab/", "/V/var/dev-c/");
        let mut s = Store(db(&[TEXT.as_bytes()], &[&wide(old)]));
        unit(&mut s, 8, &wide(old));
        let sum = checksum(&s.0);
        s.0[6..8].copy_from_slice(&sum.to_le_bytes());
        let r = rewrite(s.0.clone(), old, new, &|d| if d == wide(old) { Some(wide(new)) } else { text(new)(d) }).unwrap();
        assert_eq!(read(&r)[1], [wide(new)]);
        assert!(find(&r, "/dev-ab/").is_none());
        // left as it was
        assert!(rewrite(s.0, old, new, &|d| if d == wide(old) { Some(d.to_vec()) } else { text(new)(d) }).is_none());
    }

    #[test]
    fn refuses_what_is_not_certain() {
        let new = "/V/var/dev-cd/";
        let go = |b: Vec<u8>| rewrite(b, "/V/var/dev-ab/", new, &text(new));
        let good = db(&[TEXT.as_bytes()], &[]);
        assert!(go(good.clone()).is_some());
        for (at, what) in [(0, "magic"), (4, "version"), (6, "checksum"), (HEADER + 9, "content"), (0xe, "size")] {
            let mut b = good.clone();
            b[at] ^= 0x40;
            assert!(go(b).is_none(), "{what}");
        }
        // no checksum (lsd writes 2 after it has collected garbage), cut short
        assert!(go([&good[..6], &[2, 0], &good[8..]].concat()).is_none());
        assert!(go(good[..good.len() - 4].to_vec()).is_none());
        // the path before the device's folder written in another way, text that is none, a database that has the new device
        assert!(go(db(&[b"file:///V%20x/var/dev-ab/data"], &[])).is_none());
        assert!(go(db(&[b"\xff/V/var/dev-ab/data"], &[])).is_none());
        assert!(go(db(&[TEXT.as_bytes(), b"/V/var/dev-cd/data"], &[])).is_none());
    }
}
