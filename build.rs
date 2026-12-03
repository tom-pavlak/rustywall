use std::{env, fs, io, path::PathBuf};

fn main() -> io::Result<()> {
    println!("cargo:rerun-if-env-changed=RUSTYWALL_RELEASE_NOTICES");
    let output = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo sets OUT_DIR"));
    let notices = match env::var_os("RUSTYWALL_RELEASE_NOTICES") {
        Some(path) => {
            let path = PathBuf::from(path);
            println!("cargo:rerun-if-changed={}", path.display());
            let notices = fs::read_to_string(path)?;
            if notices.trim().is_empty() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "empty release notices",
                ));
            }
            notices
        }
        None => String::new(),
    };
    fs::write(output.join("third-party-notices.txt"), notices)
}
