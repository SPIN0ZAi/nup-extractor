# Benchmarking Methodology

`bench_nup.ps1` produces reproducible, local throughput numbers for **pack** and **extract** using real compiled binaries (`--pack` and `<input.nup> <dest_dir>` CLI modes) — zero synthetic estimates or hardcoded numbers.

## Run

```powershell
# Default: generates a 64 MiB synthetic folder inside a temp dir, packs it, extracts it, and prints a Markdown table
pwsh -File tools/benchmark/bench_nup.ps1 -ExePath target/release/NUP_Extractor.exe -SizeMB 64

# Or benchmark an existing legally acquired game/content folder
pwsh -File tools/benchmark/bench_nup.ps1 -ExePath target/release/NUP_Extractor.exe -SourceDir "D:\TestFolder"
```

## Notes
- Always run on an SSD and report CPU model, RAM, OS, and NVMe/SSD type alongside the output table.
- Windows Defender real-time scanning can skew extraction throughput dramatically; note whether an exclusion was active.
- Re-run after `cargo build --release -p nup-extractor` when evaluating I/O or Zstd changes.
