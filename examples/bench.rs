//! Parser throughput: how fast each terminal engine eats a large, realistic output stream.
//!
//! `cargo run --release --example bench [megabytes]` (default 100). Compares
//! `alacritty_terminal` (what Termite uses) with `vt100` (what RustyText uses).

use std::time::Instant;

use alacritty_terminal::Term;
use alacritty_terminal::event::VoidListener;
use alacritty_terminal::term::Config;
use alacritty_terminal::term::test::TermSize;
use alacritty_terminal::vte::ansi::Processor;

const COLUMNS: usize = 200;
const LINES: usize = 60;
const CHUNK: usize = 64 * 1024;

fn main() {
    let megabytes: usize = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(100);
    let data = sample(megabytes * 1024 * 1024);
    let mb = data.len() as f64 / (1024.0 * 1024.0);
    println!("{mb:.0} MB of mixed output (plain text, colours, unicode), {COLUMNS}×{LINES}, 10 000 lines of history\n");

    let start = Instant::now();
    let mut term = Term::new(Config { scrolling_history: 10_000, ..Config::default() }, &TermSize::new(COLUMNS, LINES), VoidListener);
    let mut parser: Processor = Processor::new();
    for chunk in data.chunks(CHUNK) {
        parser.advance(&mut term, chunk);
    }
    let seconds = start.elapsed().as_secs_f64();
    println!("alacritty_terminal  {:>6.2} s  {:>7.0} MB/s", seconds, mb / seconds);

    let start = Instant::now();
    let mut parser = vt100::Parser::new(std::num::NonZero::new(LINES as u16).unwrap(), std::num::NonZero::new(COLUMNS as u16).unwrap(), 10_000);
    for chunk in data.chunks(CHUNK) {
        parser.process(chunk);
    }
    let seconds = start.elapsed().as_secs_f64();
    println!("vt100               {:>6.2} s  {:>7.0} MB/s", seconds, mb / seconds);
}

/// Output that looks like a mix of logs, `ls --color`, compiler output and some unicode.
fn sample(size: usize) -> Vec<u8> {
    let lines: [&[u8]; 6] = [
        b"2026-12-04T11:18:02.123Z INFO  server::http  request completed method=GET path=/api/items status=200 elapsed=1.2ms\r\n",
        b"\x1b[1;34mdrwxr-xr-x\x1b[0m  12 user  staff   384 Dec  4 11:18 \x1b[1;34msrc\x1b[0m   \x1b[32mbuild.sh\x1b[0m  \x1b[31marchive.tar.gz\x1b[0m\r\n",
        b"\x1b[1m\x1b[38;5;9merror[E0502]\x1b[0m\x1b[1m: cannot borrow `*self` as mutable because it is also borrowed\x1b[0m\r\n",
        b"  \xe2\x94\x82 caf\xc3\xa9 na\xc3\xafve r\xc3\xa9sum\xc3\xa9 \xe2\x86\x92 \xe6\x97\xa5\xe6\x9c\xac\xe8\xaa\x9e \xe2\x9c\x93 \xe2\x94\x82\r\n",
        b"\x1b[38;2;255;128;0mtruecolor\x1b[48;2;20;20;60m background\x1b[0m and a fairly long line of plain text that wraps around the edge of a narrow terminal window\r\n",
        b"    Compiling alacritty_terminal v0.26.0\r\n",
    ];
    let mut data = Vec::with_capacity(size + 256);
    let mut i = 0usize;
    while data.len() < size {
        data.extend_from_slice(lines[i % lines.len()]);
        i = i.wrapping_mul(7).wrapping_add(3);
    }
    data
}
