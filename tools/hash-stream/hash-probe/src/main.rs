use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{self, Read},
    time::Instant,
};

const BUFFER_SIZE: usize = 1024 * 1024;

#[derive(Clone, Copy)]
enum Algorithm {
    Sha256,
    Blake3,
}
impl Algorithm {
    fn name(self) -> &'static str {
        match self {
            Self::Sha256 => "sha256",
            Self::Blake3 => "blake3",
        }
    }
}
struct Measurement {
    digest: String,
    bytes: u64,
}

fn stream(reader: &mut impl Read, algorithm: Algorithm) -> io::Result<Measurement> {
    let mut sha = Sha256::new();
    let mut blake = blake3::Hasher::new();
    let mut buffer = vec![0; BUFFER_SIZE];
    let mut bytes = 0u64;
    loop {
        let count = match reader.read(&mut buffer) {
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            result => result?,
        };
        if count == 0 {
            break;
        }
        bytes = bytes
            .checked_add(count as u64)
            .ok_or_else(|| io::Error::other("byte count overflow"))?;
        match algorithm {
            Algorithm::Sha256 => sha.update(&buffer[..count]),
            Algorithm::Blake3 => {
                blake.update(&buffer[..count]);
            }
        }
    }
    let digest = match algorithm {
        Algorithm::Sha256 => format!("{:x}", sha.finalize()),
        Algorithm::Blake3 => blake.finalize().to_hex().to_string(),
    };
    Ok(Measurement { digest, bytes })
}

fn run() -> io::Result<()> {
    let mut args = std::env::args_os().skip(1);
    let algorithm = match args.next().as_deref().and_then(|arg| arg.to_str()) {
        Some("sha256") => Algorithm::Sha256,
        Some("blake3") => Algorithm::Blake3,
        _ => return Err(io::Error::other("invalid arguments")),
    };
    let path = args
        .next()
        .ok_or_else(|| io::Error::other("missing input"))?;
    if args.next().is_some() {
        return Err(io::Error::other("extra arguments"));
    }
    // One file description per invocation, with the same fixed read buffer for both algorithms.
    let mut file = File::open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        return Err(io::Error::other("regular file required"));
    }
    let modified = metadata.modified()?;
    let started = Instant::now();
    let result = stream(&mut file, algorithm)?;
    let elapsed = started.elapsed().as_secs_f64();
    let after = file.metadata()?;
    if result.bytes != metadata.len()
        || after.len() != metadata.len()
        || after.modified()? != modified
    {
        return Err(io::Error::other("input changed"));
    }
    println!(
        "{{\"algorithm\":\"{}\",\"elapsed\":{elapsed:.9},\"digest\":\"{}\",\"bytes\":{}}}",
        algorithm.name(),
        result.digest,
        result.bytes
    );
    Ok(())
}
fn main() -> std::process::ExitCode {
    if run().is_err() {
        // Avoid disclosing paths, source contents, or environment in captured probe output.
        eprintln!("hash-probe failed");
        std::process::ExitCode::FAILURE
    } else {
        std::process::ExitCode::SUCCESS
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn official_known_vectors() -> io::Result<()> {
        // NIST SHA-256 example vectors and BLAKE3's official default 32-byte outputs.
        for (input, expected) in [
            (
                &b""[..],
                "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
            ),
            (
                &b"abc"[..],
                "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
            ),
        ] {
            let result = stream(&mut Cursor::new(input), Algorithm::Sha256)?;
            assert_eq!(result.digest, expected);
            assert_eq!(result.bytes, input.len() as u64);
        }
        for (input, expected) in [
            (
                vec![],
                "af1349b9f5f9a1a6a0404dea36dcc9499bcb25c9adc112b7cc9a93cae41f3262",
            ),
            (
                vec![0],
                "2d3adedff11b61f14c886e35afa036736dcd87a74d27b5c1510225d0f592e213",
            ),
            (
                vec![0, 1, 2],
                "e1be4d7a8ab5560aa4199eea339849ba8e293d55ca0a81006726d184519e647f",
            ),
        ] {
            let result = stream(&mut Cursor::new(&input), Algorithm::Blake3)?;
            assert_eq!(result.digest, expected);
            assert_eq!(result.bytes, input.len() as u64);
        }
        Ok(())
    }
    struct Chunked {
        input: Cursor<Vec<u8>>,
        chunk: usize,
        interrupted: bool,
    }
    impl Read for Chunked {
        fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
            if !self.interrupted {
                self.interrupted = true;
                return Err(io::ErrorKind::Interrupted.into());
            }
            let size = output.len().min(self.chunk);
            self.input.read(&mut output[..size])
        }
    }
    #[test]
    fn chunk_boundaries_and_interruptions_preserve_complete_digest() -> io::Result<()> {
        let input: Vec<u8> = (0..BUFFER_SIZE + 1031).map(|i| (i % 251) as u8).collect();
        for chunk in [1, 63, 1023, 1024, 1025, BUFFER_SIZE] {
            for algorithm in [Algorithm::Sha256, Algorithm::Blake3] {
                let expected = match algorithm {
                    Algorithm::Sha256 => format!("{:x}", Sha256::digest(&input)),
                    Algorithm::Blake3 => blake3::hash(&input).to_hex().to_string(),
                };
                let mut reader = Chunked {
                    input: Cursor::new(input.clone()),
                    chunk,
                    interrupted: false,
                };
                let result = stream(&mut reader, algorithm)?;
                assert_eq!(result.digest, expected);
                assert_eq!(result.bytes, input.len() as u64);
            }
        }
        Ok(())
    }
    #[test]
    fn read_failure_is_not_reported_as_a_successful_partial_digest() {
        struct Failed;
        impl Read for Failed {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                Err(io::ErrorKind::UnexpectedEof.into())
            }
        }
        for algorithm in [Algorithm::Sha256, Algorithm::Blake3] {
            assert!(
                matches!(stream(&mut Failed, algorithm), Err(error) if error.kind() == io::ErrorKind::UnexpectedEof)
            );
        }
    }
}
