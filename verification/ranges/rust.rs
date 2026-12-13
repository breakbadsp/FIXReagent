#[path = "../../src/session/ranges.rs"]
mod ranges;

fn main() {
    for a in 0..9 {
        for b in a + 1..10 {
            for start in 0..10 {
                for stop in start..10 {
                    let result = ranges::remaining(&[(a, b)], start, stop);
                    println!("{a} {b} {start} {stop} {result:?}");
                }
            }
        }
    }
}
