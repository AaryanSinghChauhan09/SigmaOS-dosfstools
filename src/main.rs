//! mkfs-fat — FAT filesystem image creator CLI.

use sigmaos_dosfstools::{
    compute_geometry, create, file_sectors, parse_size, FatType, MkfsOptions,
};
use std::env;
use std::path::PathBuf;
use std::process::ExitCode;

const USAGE: &str = "mkfs.fat [OPTIONS] DEVICE [SECTORS]
Create a FAT filesystem.

Options:
  -F TYPE       filesystem type: 12, 16, or 32
  -n LABEL      volume label
  -S N          sectors per cluster
  -f N          number of FATs (default 2)
  -r N          root directory entries (FAT12/16)
  -v            verbose
  -h, --help    show this help
  -V, --version show version
";

fn main() -> ExitCode {
    let mut opts = MkfsOptions::default();
    let mut verbose = false;
    let mut pos: Vec<String> = Vec::new();
    let mut args = env::args().skip(1).peekable();
    while let Some(a) = args.next() {
        match a.as_str() {
            "-h" | "--help" => {
                print!("{USAGE}");
                return ExitCode::SUCCESS;
            }
            "-V" | "--version" => {
                println!("mkfs-fat 0.1.0 (SigmaOS)");
                return ExitCode::SUCCESS;
            }
            "-v" => verbose = true,
            "-F" => match args.next().as_deref() {
                Some("12") => opts.fat_type = Some(FatType::Fat12),
                Some("16") => opts.fat_type = Some(FatType::Fat16),
                Some("32") => opts.fat_type = Some(FatType::Fat32),
                _ => {
                    eprintln!("mkfs.fat: bad -F type");
                    return ExitCode::from(1);
                }
            },
            "-n" => opts.label = args.next().unwrap_or_default(),
            "-S" => {
                opts.sectors_per_cluster = args.next().and_then(|s| s.parse().ok()).unwrap_or(0)
            }
            "-f" => opts.nfats = args.next().and_then(|s| s.parse().ok()).unwrap_or(2),
            "-r" => opts.root_entries = args.next().and_then(|s| s.parse().ok()).unwrap_or(512),
            _ if a.starts_with('-') => {
                eprintln!("mkfs.fat: invalid option: {a}");
                return ExitCode::from(1);
            }
            _ => pos.push(a),
        }
    }
    if pos.is_empty() {
        eprint!("{USAGE}");
        return ExitCode::from(1);
    }
    let device = PathBuf::from(&pos[0]);
    // Determine sector count: explicit arg, size suffix, or existing file size.
    let sectors = if pos.len() > 1 {
        match parse_size(&pos[1]) {
            Ok(s) if s > 0 => s,
            _ => match pos[1].parse::<u64>() {
                Ok(s) => s,
                Err(_) => {
                    eprintln!("mkfs.fat: bad sector count");
                    return ExitCode::from(1);
                }
            },
        }
    } else if device.exists() {
        match file_sectors(&device) {
            Ok(s) if s > 0 => s,
            _ => {
                eprintln!("mkfs.fat: cannot determine size");
                return ExitCode::from(1);
            }
        }
    } else {
        eprintln!("mkfs.fat: {}: No such file or directory", device.display());
        return ExitCode::from(1);
    };
    match create(&device, sectors, &opts) {
        Ok(g) => {
            if verbose {
                eprintln!(
                    "mkfs.fat: {} sectors, {:?}, {} bytes/sector, {} sectors/cluster, {} FATs, {} FAT sectors, {} clusters",
                    sectors, g.fat_type, g.bytes_per_sector, g.sec_per_clus, g.nfats, g.fat_secs, g.clusters
                );
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("mkfs.fat: {e}");
            ExitCode::from(1)
        }
    }
}
