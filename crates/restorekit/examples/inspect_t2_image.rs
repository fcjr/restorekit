//! Check a prepared macOS image without starting a restore. See the README for usage.
fn main() -> restorekit::Result<()> {
    let path = std::env::args_os()
        .nth(1)
        .expect("provide a prepared image");
    let image = restorekit::t2::inspect_image(path.as_ref())?;
    println!("macOS {} (snapshot {})", image.build, image.snapshot);
    Ok(())
}
