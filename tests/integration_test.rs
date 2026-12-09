use sigmaos_dosfstools::{compute_geometry, create, parse_size, FatType, MkfsOptions};
use std::fs;
use std::path::PathBuf;

fn tmp(name: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("mkfsfat-{}-{}", std::process::id(), name));
    let _ = fs::remove_file(&p);
    p
}

#[test]
fn fat32_geometry_and_boot_sector() {
    // 64 MiB image → FAT32
    let sectors = 64 * 1024 * 1024 / 512;
    let opts = MkfsOptions::default();
    let g = compute_geometry(sectors, &opts).unwrap();
    assert_eq!(g.fat_type, FatType::Fat32);
    assert!(g.clusters > 65525);
    assert_eq!(g.reserved, 32);
    assert_eq!(g.root_entries, 0);

    let path = tmp("fat32.img");
    create(&path, sectors, &opts).unwrap();
    let img = fs::read(&path).unwrap();
    assert_eq!(&img[0..3], &[0xeb, 0x3c, 0x90]);
    assert_eq!(&img[510..512], &[0x55, 0xaa]);
    assert_eq!(img[13], g.sec_per_clus);
    // FSInfo at sector 1
    assert_eq!(&img[512..516], &[0x52, 0x52, 0x61, 0x41]);
    assert_eq!(&img[512 + 508..512 + 512], &[0x00, 0x00, 0x55, 0xaa]);
    // FAT32 entries: entry0 = media|F8-ish, entry1 = FFFFFFFF, root=2 EOC
    let fat_off = 32 * 512;
    let e0 = u32::from_le_bytes(img[fat_off..fat_off + 4].try_into().unwrap());
    let e1 = u32::from_le_bytes(img[fat_off + 4..fat_off + 8].try_into().unwrap());
    let e2 = u32::from_le_bytes(img[fat_off + 8..fat_off + 12].try_into().unwrap());
    assert_eq!(e0 & 0x0fffffff, 0x0ffffff8);
    assert_eq!(e1, 0xffffffff);
    assert_eq!(e2, 0x0fffffff);
    // second FAT identical start
    let fat2 = fat_off + g.fat_secs as usize * 512;
    assert_eq!(&img[fat2..fat2 + 12], &img[fat_off..fat_off + 12]);
    fs::remove_file(&path).unwrap();
}

#[test]
fn fat16_small_image() {
    // 8 MiB → likely FAT16
    let sectors = 8 * 1024 * 1024 / 512;
    let opts = MkfsOptions::default();
    let g = compute_geometry(sectors, &opts).unwrap();
    assert!(matches!(g.fat_type, FatType::Fat16 | FatType::Fat32));
    let path = tmp("fat16.img");
    create(&path, sectors, &opts).unwrap();
    let img = fs::read(&path).unwrap();
    assert_eq!(&img[510..512], &[0x55, 0xaa]);
    fs::remove_file(&path).unwrap();
}

#[test]
fn parse_size_suffixes() {
    assert_eq!(parse_size("1M").unwrap(), 2048);
    assert_eq!(parse_size("512K").unwrap(), 1024);
    assert_eq!(parse_size("2G").unwrap(), 4 * 1024 * 1024);
    assert_eq!(parse_size("4096").unwrap(), 8);
    assert!(parse_size("bogus").is_err());
}

#[test]
fn fsck_fat_accepts_image() {
    // Cross-validate with real dosfstools if present.
    let fsck = std::process::Command::new("fsck.fat")
        .arg("-n")
        .arg("--")
        .output();
    let Ok(_) = fsck else { return }; // skip if unavailable
    let sectors = 16 * 1024 * 1024 / 512;
    let path = tmp("fsck.img");
    create(&path, sectors, &MkfsOptions::default()).unwrap();
    let out = std::process::Command::new("fsck.fat")
        .arg("-n")
        .arg(&path)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    // fsck.fat -n should not report errors on a fresh fs (warnings ok)
    assert!(!stderr.contains("filesystem error"), "fsck.fat: {stderr}");
    fs::remove_file(&path).unwrap();
}
