use std::{fs::File, io::Read, path::Path};

use base64::{Engine as _, engine::general_purpose::STANDARD};

pub(super) fn load(root: &Path, name: &str) -> Result<String, String> {
    let open_error = || format!("Could not open {name} for reading.\n");
    let root = root.canonicalize().map_err(|_| open_error())?;
    let path = root.join(name).canonicalize().map_err(|_| open_error())?;
    if !path.starts_with(&root) || !path.is_file() {
        return Err(open_error());
    }
    let mut file = File::open(path).map_err(|_| open_error())?;
    let mut header = [0; 29];
    if file.read_exact(&mut header[..8]).is_err() || &header[..8] != b"\x89PNG\r\n\x1a\n" {
        return Err(format!("The file {name} is not a PNG file.\n"));
    }
    if file.read_exact(&mut header[8..]).is_err()
        || header[8..12] < 13u32.to_be_bytes()[..]
        || &header[12..16] != b"IHDR"
    {
        return Err(format!("The file {name} is not a valid PNG file.\n"));
    }
    if header[16..20] != 96u32.to_be_bytes() || header[20..24] != 96u32.to_be_bytes() {
        return Err(format!(
            "The file {name} must be a 96x96 PNG image to be used as icon.\n"
        ));
    }
    let mut bytes = header.to_vec();
    file.read_to_end(&mut bytes).map_err(|_| open_error())?;
    Ok(STANDARD.encode(bytes))
}
