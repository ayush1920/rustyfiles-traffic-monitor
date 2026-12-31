//! Minimal portable plugin. Reports how long this plugin process has been running.
use std::{
    io::{self, BufRead, Write},
    time::Instant,
};
fn main() -> io::Result<()> {
    let start = Instant::now();
    let mut out = io::stdout().lock();
    for request in io::stdin().lock().lines() {
        let line = request?;
        if line.contains("\"method\":\"poll\"") {
            writeln!(
                out,
                r#"{{"v":1,"items":[{{"label":"Up","value":"{}s"}}],"tip":"Plugin uptime"}}"#,
                start.elapsed().as_secs()
            )?;
            out.flush()?;
        }
    }
    Ok(())
}
