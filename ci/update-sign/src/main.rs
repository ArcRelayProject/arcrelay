//! CI only. Keep the release secret out of the desktop build and process arguments.
use base64::{engine::general_purpose::STANDARD, Engine};
use minisign::{PublicKey, SecretKey, SecretKeyBox};
use std::{env, fs, io::BufReader, path::PathBuf};

fn sign(
    path: &std::path::Path,
    public: &PublicKey,
    secret: &SecretKey,
) -> Result<String, Box<dyn std::error::Error>> {
    let source = || fs::File::open(path).map(BufReader::new);
    let signature = minisign::sign(Some(public), secret, source()?, None, None)?;
    minisign::verify(public, &signature, source()?, true, false, false)?;
    Ok(STANDARD.encode(signature.to_string()))
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = PathBuf::from(env::args_os().nth(1).ok_or("expected artifact")?);
    let raw = match env::var_os("ARCRELAY_UPDATER_PRIVATE_KEY_FILE") {
        Some(path) => fs::read_to_string(path)?,
        None => env::var("ARCRELAY_SIGNING_PRIVATE_KEY")?,
    };
    let decoded = if raw.starts_with("untrusted comment:") {
        raw
    } else {
        String::from_utf8(STANDARD.decode(raw.trim())?)?
    };
    let boxed = SecretKeyBox::from_string(&decoded)?;
    let key = boxed
        .into_secret_key(Some(
            env::var("ARCRELAY_SIGNING_PASSWORD").unwrap_or_default(),
        ))
        .or_else(|_| SecretKeyBox::from_string(&decoded)?.into_unencrypted_secret_key())?;
    let public = PublicKey::from_file(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../src/app_update/public.key"
    ))?;
    let mut target = path.as_os_str().to_owned();
    target.push(".sig");
    fs::write(target, sign(&path, &public, &key)?)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn signature_envelope_verifies_against_the_desktop_reader() {
        let pair = minisign::KeyPair::generate_unencrypted_keypair().unwrap();
        let path = std::path::Path::new("Cargo.toml");
        let envelope = sign(path, &pair.pk, &pair.sk).unwrap();
        let key =
            minisign_verify::PublicKey::decode(&pair.pk.to_box().unwrap().into_string()).unwrap();
        let sig = minisign_verify::Signature::decode(
            &String::from_utf8(STANDARD.decode(envelope).unwrap()).unwrap(),
        )
        .unwrap();
        let mut stream = key.verify_stream(&sig).unwrap();
        for chunk in fs::read(path).unwrap().chunks(7) {
            stream.update(chunk);
        }
        stream.finalize().unwrap();
        let mut altered = key.verify_stream(&sig).unwrap();
        altered.update(b"altered");
        assert!(altered.finalize().is_err());
    }
}
