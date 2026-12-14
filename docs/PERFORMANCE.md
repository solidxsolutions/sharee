# Transfer performance

How the transfer engine was profiled and optimised, with before/after measurements.

## Summary

| Scenario | Before | After | Change |
|---|---|---|---|
| 9 GB folder, 3,000 files, files not yet scanned by antivirus (loopback) | 49.3 s (183 MB/s) | 17.7 s (509 MB/s) | **2.8× faster** |
| 5,000 small files, not yet scanned (loopback) | 90.5 s (55 files/s) | 7.4 s (679 files/s) | **12× faster** |
| 3,000 files / 3 GB, not yet scanned, simulated gigabit link | 65.8 s (46 MB/s, 39% of link) | 26.8 s (112 MB/s, 96% of link) | **2.5× faster** |
| 9 GB folder, 3,000 files, already scanned (loopback) | 14.3 s (630 MB/s) | 9.1 s (990 MB/s) | 1.6× faster |
| 20,000 small files, already scanned (loopback) | 15.0 s (1,334 files/s) | 8.5 s (2,364 files/s) | 1.8× faster |
| Single 4 GB file (loopback) | 5.0–6.1 s (654–800 MB/s) | 2.8–3.0 s (1,340–1,430 MB/s) | 1.8× faster |
| Single 4 GB file, simulated gigabit link | 105.7 MB/s (90% of link) | 117.0 MB/s (100% of link) | link-limited |
| Peak memory, 4 GB file (sender + receiver) | 101 MB | 46–63 MB | about half |

"Not yet scanned" files are freshly created ones that Windows Defender has never
opened: new photos, videos and downloads, and files after a signature update. This is
the realistic case, and it was the main cause of slow folder transfers.

## Test setup

* **PC:** Intel Core i5-1335U (10 cores, 12 threads), 32 GB RAM, Micron 3400 NVMe SSD,
  Windows 11 Pro 22H2, Microsoft Defender real-time protection on, on mains power.
* **Engines:** two engines in one process sending over loopback (127.0.0.1). This
  measures the engine itself: TLS 1.3, BLAKE3 and disk on both ends.
* **Simulated links:** an in-process TCP proxy with a shared bandwidth cap and added
  delay (gigabit Ethernet: 940 Mbit/s, 1 ms RTT; good Wi-Fi: 400 Mbit/s, 6 ms;
  weak Wi-Fi: 100 Mbit/s, 15 ms). Raw TCP was measured through the same proxy to get
  each link's ceiling (best of 1, 2, 4 and 8 streams).
* **Data:** random (incompressible) files with sizes spread log-uniformly: 9 GB in
  3,000 files (2 KB–29 MB), 20,000 files of 0.4–112 KB, a single 4 GB file.
* **CPU** is the process's user + kernel time; **memory** is the peak working set
  sampled every 50 ms. Both cover sender and receiver together.
* **Not measured:** real Wi-Fi or Ethernet between two PCs; only one PC was available.
  Use the two-PC checklist in [TESTING.md](TESTING.md): `sharee-cli send` reports speed,
  CPU and memory for each transfer.

## What was slow

Per-stage timers were added to the old engine before anything was changed.

1. **File opens ran one at a time, and each one waited for antivirus.** The sender
   opened files while holding a lock shared by all streams. On first open, Windows
   Defender scans a file before the open returns: 45–80 ms per file here, and more for
   archives, executables and Office/PDF files or on slower disks. The old engine
   therefore managed only 48–63 files/s, whatever the network speed. On loopback, a
   5,000-file folder ran at **1.0 MB/s**.
2. **The receiver stalled on its own disk writes.** Each stream read a chunk, waited
   for its hash and disk write, and only then read the next one. About 40% of receive
   time was spent waiting.
3. **Per-file work ran serially before and after the data.**
   * Before sending **Accept**, the receiver created and preallocated every file: 0.8 s
     for 3,000 files, 5–6 s for 20,000.
   * After the last byte, it renamed every file one by one: 1–7 s.
4. **Small socket reads under TLS.** The TLS library asks the socket for at most
   4–16 KB per read, which is about 250 system calls per 4 MB of data.
5. **A new buffer was allocated and zeroed for every chunk,** on both sides.
6. **Network choice was effectively random.** A PC's addresses were ordered by
   whichever interface announced itself last, so a PC with both Ethernet and Wi-Fi
   could transfer over Wi-Fi.

These were already fine and stayed as they were:
* **No round trips during the data:** no per-chunk or per-file acknowledgements.
* **No forced disk flushes per chunk.**
* **No payload encoding:** file data goes raw after a ~50-byte header.
* **Progress events at most 4 per second.**

## Automatic tuning in the desktop and mobile apps

On startup, both apps use automatic link selection, 1 MiB chunks, automatic
stream counts and adaptive LZ4 compression. The fixed chunk size keeps resume
bitmaps compatible across changes of network. Old manual tuning overrides no
longer apply. Discovery permissions, custom ports and upload limits are retained.
If a limit exists, it can be removed under Settings → Security → Discovery.

The sender probes the middle 4 KiB of each chunk of at least 16 KiB. It tries
full compression when the sample shrinks by at least 20%, then keeps the result
only if it saves over 10%. The receiver verifies the original data with BLAKE3.
This saves bandwidth on repetitive content. Already compressed media usually
stays raw and still incurs the sample cost.

To compare with compression disabled, run
`cargo test -p sharee-core --test loopback compare_auto_compression -- --ignored --nocapture`.
This sends 32 MiB of random and repeated data through a 16 MB/s sender limiter
on loopback and verifies the output. The limiter counts framed bytes before
TLS. Physical Wi-Fi throughput requires measurements between separate devices.

## What changed

* **Sender read-ahead.**
  * Up to 32 chunks or small files are opened and read at once, so antivirus scans
    overlap instead of queueing.
  * The memory budget is 32–96 MB.
  * Each file has its own lock, so opens run in parallel.
* **Header and data in one write.** Read buffers reserve room for the chunk header, so
  a chunk goes to TLS in a single write with no extra copy.
* **Receiver write pool.**
  * Streams keep reading the network while 16 workers verify and write chunks.
  * When the memory budget is full, the streams stop reading, which makes TCP slow the
    sender down.
* **Files created and finished during the transfer.**
  * Part files are created on their first chunk.
  * Each file is closed and renamed into place the moment it is complete.
  * Only choosing a free name is locked; renames run in parallel.
  * A free-disk-space check replaces up-front preallocation.
  * A small journal lets pause/resume, even across an app restart, skip files
    that were already saved.
* **Buffered socket reads under TLS.** A 256 KB read buffer sits under TLS, cutting
  system calls by about 16×.
* **Reused buffers** in two size classes (256 KB and one chunk), so memory stays
  within the budget.
* **More streams.** 8 TLS streams on LAN from the start, and 4 on Wi-Fi Direct growing
  to 8 while throughput rises. A gradual ramp-up on LAN was tried and dropped: noisy
  throughput stopped it early (72–97 MB/s versus 117 MB/s with 8 streams).
* **Fewer connections for small sends.** Up to 4 MB goes over the control connection;
  larger transfers open about one stream per 8 MB, up to 8.
* **Resilience.** A broken data stream is replaced while the others continue; the
  receiver then asks for exactly the pieces it lost (`Need`), up to 3 rounds. Before,
  one failed stream failed the whole transfer.
* **Speed-aware Wi-Fi Direct.** For 1 GB or more between two PCs that are both on
  Wi-Fi, the direct link is tried first (one radio hop instead of two). Each PC now
  announces whether each interface is wired or Wi-Fi. The receiver answers one prompt
  instead of two.
* **1 MB chunks** (was 4 MB): just as fast, half the memory (see the sweep below).
* **Fastest interface.**
  * Each PC announces the link speed of each interface. Older builds still understand
    the announcement.
  * The sender orders a device's addresses by the slower of the two ends. Wi-Fi counts
    at half its quoted rate, and wired wins ties.
  * `sharee-cli info` lists the interfaces and their speeds.
* **Progress updates.** The app merges progress updates that arrive within 100 ms
  into one redraw.
* **Fast links only.** Files are never sent over Bluetooth (about 0.2 MB/s). Bluetooth
  only finds devices and sets up Wi-Fi Direct.
* **Encryption unchanged:** mutual TLS 1.3 with AES-GCM on every connection, plus
  BLAKE3 on every chunk.

## Results in detail

### Efficiency on simulated links (files already scanned)

| Link | Raw TCP ceiling | Before | After |
|---|---|---|---|
| 940 Mbit/s, 1 ms RTT, 1 GB folder | 116.9 MB/s | 99.5 MB/s (85%) | 110.6 MB/s (95%) |
| 940 Mbit/s, 1 ms RTT, 4 GB file | 116.9 MB/s | 105.7 MB/s (90%) | 117.0 MB/s (100%) |
| 400 Mbit/s, 6 ms RTT, 1 GB folder | 49.9 MB/s | 48.3 MB/s (97%) | 49.6 MB/s (99%) |
| 100 Mbit/s, 15 ms RTT, 300 MB folder | 12.5 MB/s | 12.2 MB/s (98%) | 12.4 MB/s (99%) |

### Files not yet scanned by antivirus

| Data | Path | Before | After |
|---|---|---|---|
| 3,000 files, 9 GB | loopback | 49.3 s · 183 MB/s · 61 files/s | 17.7 s · 509 MB/s · 170 files/s |
| 5,000 files, 100 MB | loopback | 90.5 s · 55 files/s | 7.4 s · 679 files/s |
| 3,000 files, 3 GB | 940 Mbit/s link | 65.8 s · 46 MB/s (39%) | 26.8 s · 112 MB/s (96%) |
| 5,000 files, 100 MB | 940 Mbit/s link | 78.8 s · 63 files/s | 11.1 s · 450 files/s |

### CPU and memory (sender + receiver in one process)

| Run | Before: CPU / peak RAM | After: CPU / peak RAM |
|---|---|---|
| 4 GB file, loopback | 3.4–4.1 s / 101 MB | 2.4 s / 46–63 MB |
| 9 GB folder, loopback, already scanned | 14.5 s / 90 MB | 10.4–12.5 s / 87–130 MB |
| 9 GB folder, loopback, not yet scanned | 8.9 s / 54 MB | 18.2 s / 133 MB |
| 20,000 small files, loopback | 6.1 s / 47 MB | 19.7–22.4 s / 117 MB |
| 1 GB folder, 940 Mbit/s link | 2.7 s / 87 MB | 1.4–3.0 s / 73 MB |

More parallel file work costs CPU. Creating thousands of files at once makes NTFS and
Defender contend, so many-small-file runs use 2–3 cores instead of one, about 20% of
this 12-thread CPU at peak. Large files use less CPU than before. Memory stays under
about 130 MB for both sides together.

### Chunk size sweep (loopback, files already scanned, best of 2–3 runs)

| Chunk | 4 GB file | 1 GB folder (400 files) | Peak RAM |
|---|---|---|---|
| 256 KB | 1,042 MB/s | 668 MB/s | 52 MB |
| 512 KB | 1,342 MB/s | 904 MB/s | 61 MB |
| **1 MB** (default) | 1,433 MB/s | 1,151 MB/s | 63 MB |
| 2 MB | 1,296 MB/s | 1,108 MB/s | 78 MB |
| 4 MB | 1,359 MB/s | 1,142 MB/s | 124 MB |
| 8 MB | 1,050 MB/s | 1,210 MB/s | 218 MB |

### Reference ceilings on this PC

| | |
|---|---|
| Windows file copy, 4 threads, 3,000 files / 9 GB | 3.4 s (2,690 MB/s) |
| Windows file copy, 4 threads, 20,000 small files | 9.2 s (2,178 files/s) |
| Raw TCP over loopback | 3.6–4.3 GB/s |

Sharee now moves small files about as fast as a local 4-thread Windows copy, even with
encryption and hashing on top. Below that, the limit is how fast NTFS and Defender
create and close files.

## Why a 9 GB / 3,000-file folder could take an hour

2.5 MB/s for 3,000 files works out to about 1.2 s per file. The old engine paid each
file's antivirus scan one file at a time. That cost 45–80 ms per file here, and far
more on a slower disk or for file types Defender inspects deeply. Wi-Fi itself also
often delivers well under its quoted rate, especially when both PCs share one access
point. The new engine overlaps up to 32 scans and keeps the link full. Measure the
real two-PC speed with `sharee-cli send` (see [TESTING.md](TESTING.md)).

## Known limits

* **Real networks not measured here:** Wi-Fi and Ethernet between two PCs still need
  testing on your second PC.
* **One extra copy each way in TLS:** plaintext is copied into the TLS library when
  sending and out of it when receiving. Avoiding that needs kernel TLS, which Windows
  does not offer to applications.
* **Fixed 4 MB socket buffers:** setting them turns off Windows' automatic tuning, but
  they are enough for 1 Gbit/s at 30 ms RTT on each of the 8 streams.
* **Very small files** are bounded by Windows file creation and antivirus (about
  1,000–2,500 files/s on this PC).
