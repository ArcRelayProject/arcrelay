//! Isolated Rune-to-browser drag probe, using generated fixtures only.
//! See docs/clipboard-drag-probe.md for commands and coverage limits.
use image::ImageEncoder;
use rune::{col, text, AppSpec, Cx, DragItem, El};
use sha2::{Digest, Sha256};
use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    path::PathBuf,
};

const TEXT: &str = "你好，ArcRelay 👋\nUnicode text: café & <tags>";
const HTML: &str =
    "<p><strong>你好，ArcRelay 👋</strong></p><p>Unicode text: café &amp; &lt;tags&gt;</p>";
const FILE_TEXT: &str = "ArcRelay generated drag fixture\n你好，文件 👋\n";
#[derive(Default)]
struct Fixtures {
    directory: PathBuf,
    image: PathBuf,
    file: PathBuf,
    png: Vec<u8>,
}

fn fixtures() -> Result<Fixtures, Box<dyn std::error::Error>> {
    let directory = std::env::temp_dir().join(format!(
        "arcrelay-clipboard-drag-probe-{}",
        uuid::Uuid::new_v4()
    ));
    std::fs::create_dir_all(&directory)?;
    let image = directory.join("你好 image #1%.png");
    let file = directory.join("说明 notes #2%.txt");
    let mut pixels = image::RgbaImage::new(160, 100);
    for (x, y, pixel) in pixels.enumerate_pixels_mut() {
        *pixel = image::Rgba([20 + (x / 2) as u8, 90 + y as u8, 180, 255]);
    }
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png).write_image(
        pixels.as_raw(),
        160,
        100,
        image::ExtendedColorType::Rgba8,
    )?;
    std::fs::write(&image, &png)?;
    std::fs::write(&file, FILE_TEXT)?;
    let expected = serde_json::json!({
        "text": TEXT,
        "html": HTML,
        "files": [
            { "name": image.file_name().unwrap().to_str().unwrap(), "type": "image/png", "size": png.len(), "sha256": format!("{:x}", Sha256::digest(&png)) },
            { "name": file.file_name().unwrap().to_str().unwrap(), "type": "text/plain", "size": FILE_TEXT.len(), "sha256": format!("{:x}", Sha256::digest(FILE_TEXT.as_bytes())) }
        ]
    });
    std::fs::write(
        directory.join("expected.json"),
        serde_json::to_vec_pretty(&expected)?,
    )?;
    std::fs::write(
        directory.join("index.html"),
        include_str!("fixtures/clipboard-drag-drop.html"),
    )?;
    Ok(Fixtures {
        directory,
        image,
        file,
        png,
    })
}

fn serve_one(mut stream: TcpStream, directory: &std::path::Path) -> std::io::Result<()> {
    stream.set_read_timeout(Some(std::time::Duration::from_secs(3)))?;
    let mut data = Vec::new();
    let mut buffer = [0_u8; 4096];
    let header_end = loop {
        let count = stream.read(&mut buffer)?;
        if count == 0 {
            return Ok(());
        }
        data.extend_from_slice(&buffer[..count]);
        if data.len() > 65_536 {
            return Ok(());
        }
        if let Some(offset) = data.windows(4).position(|bytes| bytes == b"\r\n\r\n") {
            break offset + 4;
        }
    };
    let headers = String::from_utf8_lossy(&data[..header_end]).into_owned();
    let request = headers.lines().next().unwrap_or_default();
    let (status, content_type, body) = if request.starts_with("GET /expected.json ") {
        (
            "200 OK",
            "application/json",
            std::fs::read(directory.join("expected.json"))?,
        )
    } else if request.starts_with("GET / ") {
        (
            "200 OK",
            "text/html; charset=utf-8",
            std::fs::read(directory.join("index.html"))?,
        )
    } else if request.starts_with("POST /report ") {
        let content_length = headers
            .lines()
            .find_map(|line| {
                let (name, value) = line.split_once(':')?;
                name.eq_ignore_ascii_case("content-length")
                    .then(|| value.trim().parse::<usize>().ok())
                    .flatten()
            })
            .unwrap_or(0)
            .min(65_536);
        while data.len() < header_end + content_length {
            let count = stream.read(&mut buffer)?;
            if count == 0 {
                break;
            }
            data.extend_from_slice(&buffer[..count]);
        }
        if data.len() >= header_end + content_length {
            let body = &data[header_end..header_end + content_length];
            let mut report = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(directory.join("reports.jsonl"))?;
            report.write_all(body)?;
            report.write_all(b"\n")?;
            println!("BROWSER_REPORT {}", String::from_utf8_lossy(body));
        }
        ("200 OK", "text/plain", b"ok".to_vec())
    } else {
        ("404 Not Found", "text/plain", b"not found".to_vec())
    };
    write!(stream, "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n", body.len())?;
    stream.write_all(&body)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let fixtures = fixtures()?;
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    let browser_url = format!("http://{}/", listener.local_addr()?);
    println!("BROWSER_URL {browser_url}");
    println!("FIXTURES {}", fixtures.directory.display());
    println!(
        "Drag generated sources into the local browser fixture. Ctrl-C stops this isolated probe."
    );
    let directory = fixtures.directory.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            if let Err(error) = serve_one(stream, &directory) {
                eprintln!("probe HTTP: {error}");
            }
        }
    });
    AppSpec::new("ArcRelay drag probe", (340., 380.), Fixtures::default, view)
        .with_state(fixtures)
        .run();
    Ok(())
}
fn view(_: &Fixtures, _: &mut Cx<Fixtures>) -> El {
    let buttons = ["PNG", "File", "Two files", "Unicode text", "HTML"];
    col()
        .w_full()
        .h_full()
        .padding(22.)
        .gap(9.)
        .fill(rune::hex("#f4f5fa").unwrap())
        .children(buttons.into_iter().enumerate().map(|(kind, title)| {
            text(title)
                .key(title)
                .padding(13.)
                .radius(9.)
                .fill(rune::hex("#ffffff").unwrap())
                .drag_out(move |f: &Fixtures| {
                    let item = DragItem::new();
                    Some(match kind {
                        0 => item
                            .file(&f.image)
                            .image(rune::DragImage::png(f.png.clone())),
                        1 => item.file(&f.file),
                        2 => item.file(&f.image).file(&f.file),
                        3 => item.text(TEXT),
                        _ => item.text(TEXT).data("text/html", HTML.as_bytes().to_vec()),
                    })
                })
                .on_drag_end(move |_: &mut Fixtures, outcome, _| {
                    println!("NATIVE_END kind={title} outcome={outcome:?}")
                })
        }))
}
