//! SigmaOS-dosfstools — mkfs.fat(8)-compatible FAT filesystem creator.
//!
//! Creates FAT12/FAT16/FAT32 filesystem images: boot sector BPB,
//! FSInfo + backup boot (FAT32), FAT tables with EOC markers, root
//! directory area. Geometry follows dosfstools conventions.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::Path;

/// Errors raised by this component.
#[derive(Debug, thiserror::Error)]
pub enum ComponentError {
    /// I/O failure.
    #[error("{0}")]
    Io(#[from] io::Error),
    /// Bad parameters.
    #[error("{0}")]
    Usage(String),
}

/// Result alias.
pub type ComponentResult<T> = Result<T, ComponentError>;

/// FAT filesystem type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FatType {
    /// FAT12 (< 4085 clusters).
    Fat12,
    /// FAT16 (4085..=65525 clusters).
    Fat16,
    /// FAT32 (> 65525 clusters).
    Fat32,
}

/// mkfs options.
#[derive(Debug, Clone)]
pub struct MkfsOptions {
    /// Filesystem type (None = auto).
    pub fat_type: Option<FatType>,
    /// Volume label (max 11 chars).
    pub label: String,
    /// Sectors per cluster (0 = auto).
    pub sectors_per_cluster: u8,
    /// Number of FATs (default 2).
    pub nfats: u8,
    /// Root directory entries for FAT12/16 (default 512).
    pub root_entries: u16,
    /// OEM name string (8 bytes).
    pub oem: String,
    /// Media descriptor byte.
    pub media: u8,
}

impl Default for MkfsOptions {
    fn default() -> Self {
        Self {
            fat_type: None,
            label: String::new(),
            sectors_per_cluster: 0,
            nfats: 2,
            root_entries: 512,
            oem: "MSDOS5.0".into(),
            media: 0xf8,
        }
    }
}

/// Computed geometry.
#[derive(Debug, Clone)]
pub struct Geometry {
    /// FAT type used.
    pub fat_type: FatType,
    /// Total sectors in image.
    pub total_sectors: u64,
    /// Bytes per sector (512).
    pub bytes_per_sector: u32,
    /// Sectors per cluster.
    pub sec_per_clus: u8,
    /// Reserved sector count.
    pub reserved: u16,
    /// Number of FATs.
    pub nfats: u8,
    /// Root directory entries (FAT12/16).
    pub root_entries: u16,
    /// Root directory sectors.
    pub root_dir_sectors: u32,
    /// Sectors per FAT.
    pub fat_secs: u32,
    /// Total data clusters.
    pub clusters: u32,
    /// First data sector.
    pub data_start: u64,
}

const SECTOR: u32 = 512;

/// Choose FAT type from cluster count (dosfstools boundaries).
pub fn fat_type_for_clusters(clusters: u32) -> FatType {
    if clusters < 4085 {
        FatType::Fat12
    } else if clusters <= 65525 {
        FatType::Fat16
    } else {
        FatType::Fat32
    }
}

fn entry_bits(t: FatType) -> u32 {
    match t {
        FatType::Fat12 => 12,
        FatType::Fat16 => 16,
        FatType::Fat32 => 32,
    }
}

fn max_clusters(t: FatType) -> u32 {
    match t {
        FatType::Fat12 => 4084,
        FatType::Fat16 => 65525,
        FatType::Fat32 => 0x0fff_fff4,
    }
}

/// Compute geometry for `total_sectors`.
pub fn compute_geometry(total_sectors: u64, opts: &MkfsOptions) -> ComponentResult<Geometry> {
    if total_sectors < 16 {
        return Err(ComponentError::Usage("image too small".into()));
    }
    // Auto-detect: estimate with FAT32 assumptions, then recompute if the
    // resulting cluster count calls for a smaller FAT type.
    if opts.fat_type.is_none() {
        let g32 = compute_geometry_as(total_sectors, opts, FatType::Fat32)?;
        let real = fat_type_for_clusters(g32.clusters);
        if real != FatType::Fat32 {
            return compute_geometry_as(total_sectors, opts, real);
        }
        return Ok(g32);
    }
    compute_geometry_as(total_sectors, opts, opts.fat_type.unwrap())
}

fn compute_geometry_as(
    total_sectors: u64,
    opts: &MkfsOptions,
    fat_type: FatType,
) -> ComponentResult<Geometry> {
    let reserved: u16 = match fat_type {
        FatType::Fat32 => 32,
        _ => 1,
    };
    let root_entries = if fat_type == FatType::Fat32 {
        0
    } else {
        opts.root_entries.max(16)
    };
    let root_dir_sectors = (root_entries as u64 * 32 + SECTOR as u64 - 1) / SECTOR as u64;
    let nfats = opts.nfats.max(1);

    // sectors per cluster: user override or auto (smallest pow2 keeping
    // cluster count in range and cluster size <= 32KiB where possible).
    let spc = if opts.sectors_per_cluster > 0 {
        opts.sectors_per_cluster
    } else {
        let mut s = 1u8;
        // grow until clusters fit fat_type max or cluster size reasonable
        loop {
            let avail =
                total_sectors.saturating_sub(reserved as u64 + root_dir_sectors + nfats as u64 * 1);
            let clusters = avail / s as u64;
            if clusters <= max_clusters(fat_type) as u64 || s >= 128 {
                break s;
            }
            // prefer cluster size >= 4KiB for FAT32, smaller for FAT12/16
            let min_spc = match fat_type {
                FatType::Fat32 => 8,
                FatType::Fat16 => 4,
                FatType::Fat12 => 1,
            };
            if clusters > 0 && s >= min_spc {
                // check if we can stop: clusters still fit
                if clusters <= max_clusters(fat_type) as u64 {
                    break s;
                }
            }
            s *= 2;
            if s > 128 {
                break 128;
            }
        }
    };

    // Iterate FAT size to fixpoint; detect 2-cycles by keeping the
    // larger of the last two candidates (a bigger FAT is always safe).
    let mut fat_secs: u32 = 1;
    let mut prev_fat: u32 = 0;
    for _ in 0..64 {
        let data_secs = total_sectors
            .saturating_sub(reserved as u64)
            .saturating_sub(nfats as u64 * fat_secs as u64)
            .saturating_sub(root_dir_sectors);
        let cl = (data_secs / spc as u64) as u32;
        let entries_needed = cl.saturating_add(2);
        let new_fat = ((entries_needed as u64 * entry_bits(fat_type) as u64 + SECTOR as u64 * 8
            - 1)
            / (SECTOR as u64 * 8)) as u32;
        if new_fat == fat_secs || new_fat == 0 {
            fat_secs = new_fat.max(1);
            break;
        }
        if new_fat == prev_fat {
            fat_secs = fat_secs.max(new_fat);
            break;
        }
        prev_fat = fat_secs;
        fat_secs = new_fat;
    }

    // Recompute clusters with final fat_secs.
    let data_secs = total_sectors
        .saturating_sub(reserved as u64)
        .saturating_sub(nfats as u64 * fat_secs as u64)
        .saturating_sub(root_dir_sectors);
    let clusters = (data_secs / spc as u64) as u32;

    if clusters > max_clusters(fat_type) {
        return Err(ComponentError::Usage(format!(
            "too many clusters ({clusters}) for {:?}; use -F 32 or larger -S",
            fat_type
        )));
    }
    let chosen = fat_type;

    let data_start = reserved as u64 + nfats as u64 * fat_secs as u64 + root_dir_sectors as u64;
    Ok(Geometry {
        fat_type: chosen,
        total_sectors,
        bytes_per_sector: SECTOR,
        sec_per_clus: spc,
        reserved,
        nfats,
        root_entries,
        root_dir_sectors: root_dir_sectors as u32,
        fat_secs,
        clusters,
        data_start,
    })
}

fn put16(b: &mut [u8], off: usize, v: u16) {
    b[off..off + 2].copy_from_slice(&v.to_le_bytes());
}
fn put32(b: &mut [u8], off: usize, v: u32) {
    b[off..off + 4].copy_from_slice(&v.to_le_bytes());
}

fn label_bytes(label: &str) -> [u8; 11] {
    let mut b = [b' '; 11];
    for (i, c) in label.chars().take(11).enumerate() {
        b[i] = c.to_ascii_uppercase() as u8;
    }
    b
}

/// Build the boot sector (512 bytes) for `g`.
pub fn boot_sector(g: &Geometry, opts: &MkfsOptions) -> [u8; 512] {
    let mut b = [0u8; 512];
    b[0] = 0xeb;
    b[1] = 0x3c;
    b[2] = 0x90;
    let oem = opts.oem.as_bytes();
    b[3..3 + oem.len().min(8)].copy_from_slice(&oem[..oem.len().min(8)]);
    put16(&mut b, 11, g.bytes_per_sector as u16);
    b[13] = g.sec_per_clus;
    put16(&mut b, 14, g.reserved);
    b[16] = g.nfats;
    put16(&mut b, 17, g.root_entries);
    if g.total_sectors < 65536 {
        put16(&mut b, 19, g.total_sectors as u16);
    }
    b[21] = opts.media;
    put16(&mut b, 22, 32); // sectors per track (typical floppy-ish)
    put16(&mut b, 24, 64); // heads
    put32(&mut b, 28, 0); // hidden sectors
    if g.total_sectors >= 65536 {
        put32(&mut b, 32, g.total_sectors as u32);
    }
    match g.fat_type {
        FatType::Fat12 | FatType::Fat16 => {
            put16(&mut b, 22, g.fat_secs as u16); // sectors per FAT
        }
        FatType::Fat32 => {
            put16(&mut b, 22, 0);
            put32(&mut b, 36, g.fat_secs);
            put16(&mut b, 40, 0); // extended flags
            put16(&mut b, 42, 0); // fs version
            put32(&mut b, 44, 2); // root cluster
            put16(&mut b, 48, 1); // fsinfo sector
            put16(&mut b, 50, 6); // backup boot sector
            for off in 52..64 {
                b[off] = 0;
            }
        }
    }
    // Extended BPB + volume label.
    let (drv, sig_off, label_off, fstype_off) = match g.fat_type {
        FatType::Fat32 => (64usize, 66usize, 71usize, 82usize),
        _ => (36usize, 38usize, 43usize, 54usize),
    };
    b[drv] = 0x80;
    b[sig_off] = 0x29;
    let vol_id: u32 = 0x1234_5678;
    put32(&mut b, sig_off + 1, vol_id);
    let lbl = label_bytes(&opts.label);
    b[label_off..label_off + 11].copy_from_slice(&lbl);
    let fst = match g.fat_type {
        FatType::Fat12 => b"FAT12   ",
        FatType::Fat16 => b"FAT16   ",
        FatType::Fat32 => b"FAT32   ",
    };
    b[fstype_off..fstype_off + 8].copy_from_slice(fst);
    b[510] = 0x55;
    b[511] = 0xaa;
    b
}

/// Write FAT table sectors with EOC markers.
fn write_fat<W: Write>(w: &mut W, g: &Geometry, media: u8) -> io::Result<()> {
    let fat_bytes = g.fat_secs as usize * SECTOR as usize;
    let mut fat = vec![0u8; fat_bytes];
    // Entry 0: media descriptor | reserved bits.
    // Entry 1: EOC.
    let eoc: u32 = match g.fat_type {
        FatType::Fat12 => 0x0fff,
        FatType::Fat16 => 0xffff,
        FatType::Fat32 => 0xffff_ffff,
    };
    match g.fat_type {
        FatType::Fat12 => {
            let e0 = 0x0ff8 | (media as u32 & 0x0f);
            put_fat12(&mut fat, 0, e0);
            put_fat12(&mut fat, 1, eoc);
        }
        FatType::Fat16 => {
            put16(&mut fat, 0, 0xfff8 | (media as u16 & 0x0f));
            put16(&mut fat, 2, eoc as u16);
        }
        FatType::Fat32 => {
            put32(&mut fat, 0, 0x0fff_fff8 | (media as u32 & 0x0f));
            put32(&mut fat, 4, 0xffff_ffff);
            put32(&mut fat, 8, 0x0fff_ffff); // root cluster EOC
        }
    }
    w.write_all(&fat)?;
    Ok(())
}

fn put_fat12(fat: &mut [u8], idx: u32, val: u32) {
    let bit = idx * 12;
    let byte = (bit / 8) as usize;
    let off = (bit % 8) as u32;
    let v = ((fat[byte] as u32) | ((fat.get(byte + 1).copied().unwrap_or(0) as u32) << 8))
        & !(0xfff << off)
        | (val << off);
    fat[byte] = (v & 0xff) as u8;
    if byte + 1 < fat.len() {
        fat[byte + 1] = ((v >> 8) & 0xff) as u8;
    }
}

/// Build FSInfo sector (FAT32 only).
fn fsinfo_sector() -> [u8; 512] {
    let mut b = [0u8; 512];
    put32(&mut b, 0, 0x4161_5252); // lead sig
    put32(&mut b, 484, 0x6141_7272); // struct sig
    put32(&mut b, 488, g_free_count_placeholder());
    put32(&mut b, 492, 3); // next free (root=2 used)
    put32(&mut b, 508, 0xaa55_0000); // trail sig
    b
}

fn g_free_count_placeholder() -> u32 {
    0xffff_ffff // unknown → 0xFFFFFFFF means "compute"
}

/// Create a FAT filesystem image at `path` with `total_sectors` sectors.
pub fn create(path: &Path, total_sectors: u64, opts: &MkfsOptions) -> ComponentResult<Geometry> {
    let g = compute_geometry(total_sectors, opts)?;
    let total_bytes = total_sectors * SECTOR as u64;
    let file = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(path)?;
    file.set_len(total_bytes)?;
    let mut w = io::BufWriter::new(file);

    // Boot sector at 0.
    let bs = boot_sector(&g, opts);
    w.write_all(&bs)?;

    // Reserved sectors 1..reserved: FSInfo at sector 1 for FAT32, backup
    // boot at sector 6.
    let zero = [0u8; 512];
    for s in 1..g.reserved as u64 {
        if g.fat_type == FatType::Fat32 && s == 1 {
            w.write_all(&fsinfo_sector())?;
        } else if g.fat_type == FatType::Fat32 && s == 6 {
            w.write_all(&bs)?;
        } else {
            w.write_all(&zero)?;
        }
    }

    // FAT tables.
    for _ in 0..g.nfats {
        write_fat(&mut w, &g, opts.media)?;
    }

    // Root directory area (FAT12/16) — zeroed.
    for _ in 0..g.root_dir_sectors {
        w.write_all(&zero)?;
    }

    // Data area — leave sparse (file already sized); write zeros is slow
    // for huge images, so seek to end.
    w.flush()?;
    Ok(g)
}

/// Parse size suffixes like "32M", "1G", "512K", or raw sector count.
pub fn parse_size(s: &str) -> ComponentResult<u64> {
    let s = s.trim();
    if s.is_empty() {
        return Err(ComponentError::Usage("empty size".into()));
    }
    let (num, mult) = if let Some(stripped) = s.strip_suffix('K').or_else(|| s.strip_suffix('k')) {
        (stripped, 1024u64)
    } else if let Some(stripped) = s.strip_suffix('M').or_else(|| s.strip_suffix('m')) {
        (stripped, 1024 * 1024)
    } else if let Some(stripped) = s.strip_suffix('G').or_else(|| s.strip_suffix('g')) {
        (stripped, 1024 * 1024 * 1024)
    } else {
        (s, 1u64)
    };
    let n: u64 = num
        .parse()
        .map_err(|_| ComponentError::Usage(format!("bad size: {s}")))?;
    Ok(n * mult / SECTOR as u64)
}

/// Get file size in sectors (for existing image files).
pub fn file_sectors(path: &Path) -> ComponentResult<u64> {
    let md = fs::metadata(path)?;
    Ok((md.len() + SECTOR as u64 - 1) / SECTOR as u64)
}
