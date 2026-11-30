fn main() {
    println!(
        "Schim workspace initialized (core={}, pal={}, render={})",
        schim_core::crate_version(),
        schim_pal::crate_version(),
        schim_render::crate_version()
    );
}
