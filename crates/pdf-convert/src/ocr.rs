//! Reading words from pictures of pages with Tesseract, a separate program on this computer.
//! Nothing is sent anywhere. Tesseract gets one page picture through a pipe.

use pdf_core::{Error, PageFrame, PageWord, Result};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// Bytes read from the program for one page.
const MAX_OUTPUT_BYTES: u64 = 16 * 1024 * 1024;
/// Longest time for one page.
const PAGE_TIME: Duration = Duration::from_secs(180);
/// Words Tesseract itself hardly believes, from 0 to 100.
const MIN_CONFIDENCE: f64 = 30.0;

/// Letters a page may have and still count as a scan, for example a page number.
const FEW_LETTERS: usize = 20;

/// Whether a page has text of its own.
pub fn has_text(layout: &pdf_render::PageLayout) -> bool {
    let letters = layout
        .glyphs
        .iter()
        .filter(|glyph| glyph.text.chars().any(char::is_alphanumeric));
    letters.take(FEW_LETTERS).count() == FEW_LETTERS
}

/// Dots per inch for reading a page: 300, or less for very large pages.
pub fn reading_dpi(frame: &PageFrame) -> u16 {
    let [width, height] = frame.size.map(|value| (value / 72.0).max(0.01));
    let pixels = (pdf_render::MAX_PIXELS as f64 * 0.95 / (width * height)).sqrt();
    let side = f64::from(pdf_render::MAX_DIMENSION - 1) / width.max(height);
    pixels.min(side).clamp(36.0, 300.0) as u16
}

/// An installed Tesseract with its languages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reader {
    program: PathBuf,
    pub languages: Vec<String>,
}

/// A word in pixels of the page picture.
#[derive(Debug, Clone, PartialEq)]
struct Seen {
    text: String,
    left: f64,
    top: f64,
    right: f64,
    bottom: f64,
}

fn command(program: &Path) -> Command {
    let mut command = Command::new(program);
    // Its own threads slow Tesseract down on most pages.
    command
        .env("OMP_THREAD_LIMIT", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

/// Wait for the end of a program and return its output, or stop it when it takes too long.
fn finish(mut child: Child, input: Option<Vec<u8>>, time: Duration) -> Result<Vec<u8>> {
    let failed = || Error::Refused("Tesseract could not read this page");
    let output = child.stdout.take().ok_or_else(failed)?;
    let reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let read = output.take(MAX_OUTPUT_BYTES + 1).read_to_end(&mut bytes);
        read.map(|_| bytes)
    });
    let writer = child.stdin.take().zip(input).map(|(mut pipe, bytes)| {
        // The program may stop reading early; its exit status tells the rest.
        std::thread::spawn(move || drop(pipe.write_all(&bytes)))
    });
    let end = Instant::now() + time;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < end => {
                std::thread::sleep(Duration::from_millis(10));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(Error::Limit("reading this page took too long"));
            }
        }
    };
    if let Some(writer) = writer {
        let _ = writer.join();
    }
    let bytes = reader.join().map_err(|_| failed())?.map_err(|_| failed())?;
    if !status.success() || bytes.len() as u64 > MAX_OUTPUT_BYTES {
        return Err(failed());
    }
    Ok(bytes)
}

impl Reader {
    /// Look for Tesseract in the usual places. The current folder is never searched.
    pub fn find() -> Option<Self> {
        let name = if cfg!(windows) {
            "tesseract.exe"
        } else {
            "tesseract"
        };
        let mut folders = std::env::var_os("PATH")
            .map(|path| std::env::split_paths(&path).collect::<Vec<_>>())
            .unwrap_or_default();
        // Programs started from the desktop often get a short search path.
        #[cfg(windows)]
        for variable in ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"] {
            if let Some(folder) = std::env::var_os(variable) {
                let folder = PathBuf::from(folder);
                folders.push(folder.join("Tesseract-OCR"));
                folders.push(folder.join("Programs").join("Tesseract-OCR"));
            }
        }
        #[cfg(not(windows))]
        folders.extend(["/usr/bin", "/usr/local/bin", "/opt/homebrew/bin"].map(PathBuf::from));
        folders
            .into_iter()
            .filter(|folder| folder.is_absolute())
            .map(|folder| folder.join(name))
            .filter(|program| program.is_file())
            .find_map(|program| Self::at(program).ok())
    }

    /// Use this program.
    pub fn at(program: PathBuf) -> Result<Self> {
        let child = command(&program)
            .arg("--list-langs")
            .stdout(Stdio::piped())
            .spawn()?;
        let output = finish(child, None, Duration::from_secs(20))?;
        let mut languages = String::from_utf8_lossy(&output)
            .lines()
            .skip(1)
            .map(str::trim)
            .filter(|name| is_language(name) && !["osd", "equ", "snum"].contains(name))
            .map(str::to_owned)
            .collect::<Vec<_>>();
        languages.sort();
        languages.dedup();
        if languages.is_empty() {
            return Err(Error::Refused("Tesseract has no language installed"));
        }
        Ok(Self { program, languages })
    }

    /// Words in a PNG picture of a page, placed in page points.
    pub fn read(
        &self,
        png: Vec<u8>,
        dpi: u16,
        languages: &[String],
        frame: &PageFrame,
    ) -> Result<Vec<PageWord>> {
        if languages.is_empty()
            || languages
                .iter()
                .any(|language| !self.languages.contains(language))
        {
            return Err(Error::Invalid("choose installed languages"));
        }
        let child = command(&self.program)
            .args(["stdin", "stdout", "-l", &languages.join("+"), "--dpi"])
            .arg(dpi.to_string())
            .arg("tsv")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let output = finish(child, Some(png), PAGE_TIME)?;
        let scale = f64::from(dpi) / 72.0;
        Ok(parse(&String::from_utf8_lossy(&output))
            .into_iter()
            .map(|word| {
                let corner = |x: f64, y: f64| frame.point([x / scale, y / scale]);
                PageWord {
                    quad: [
                        corner(word.left, word.bottom),
                        corner(word.right, word.bottom),
                        corner(word.right, word.top),
                        corner(word.left, word.top),
                    ],
                    text: word.text,
                }
            })
            .collect())
    }
}

fn is_language(name: &str) -> bool {
    !name.is_empty()
        && name.len() < 64
        && !name.starts_with('-')
        && name
            .chars()
            .all(|value| value.is_ascii_alphanumeric() || "_-/".contains(value))
}

/// Words of Tesseract's table. A word gets the height of its line, so that a selection over
/// a line looks even.
fn parse(table: &str) -> Vec<Seen> {
    let mut words = Vec::new();
    let mut line = None;
    for row in table.lines().skip(1) {
        let cells = row.splitn(12, '\t').collect::<Vec<_>>();
        let [
            level,
            _,
            _,
            _,
            _,
            _,
            left,
            top,
            width,
            height,
            confidence,
            text,
        ] = cells[..]
        else {
            continue;
        };
        let place = [left, top, width, height].map(|value| value.parse::<f64>().ok());
        let [Some(left), Some(top), Some(width), Some(height)] = place else {
            continue;
        };
        if ![left, top, width, height]
            .iter()
            .all(|value| (0.0..=100_000.0).contains(value))
        {
            continue;
        }
        if level == "4" {
            line = Some((top, height));
        }
        let text = text.trim();
        let sure = confidence
            .parse::<f64>()
            .is_ok_and(|value| value >= MIN_CONFIDENCE);
        if level != "5"
            || !sure
            || text.is_empty()
            || text.len() > pdf_core::MAX_WORD_BYTES
            || width < 1.0
            || height < 1.0
        {
            continue;
        }
        // The line of a slanted scan is much higher than its words.
        let (top, height) = line
            .filter(|(y, tall)| *tall <= height * 2.0 && *y <= top && y + tall >= top + height)
            .unwrap_or((top, height));
        words.push(Seen {
            text: text.to_owned(),
            left,
            top,
            right: left + width,
            bottom: top + height,
        });
        if words.len() >= pdf_core::MAX_PAGE_WORDS {
            break;
        }
    }
    words
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    const HEAD: &str = "level\tpage_num\tblock_num\tpar_num\tline_num\tword_num\tleft\ttop\twidth\theight\tconf\ttext\n";

    #[test]
    fn a_table_becomes_words_as_high_as_their_line() {
        let table = format!(
            "{HEAD}1\t1\t0\t0\t0\t0\t0\t0\t600\t800\t-1\t\n\
             4\t1\t1\t1\t1\t0\t10\t100\t200\t30\t-1\t\n\
             5\t1\t1\t1\t1\t1\t10\t105\t80\t20\t96.5\tHello\n\
             5\t1\t1\t1\t1\t2\t100\t100\t110\t30\t91\twörld\n\
             5\t1\t1\t1\t1\t3\t220\t100\t10\t30\t12\tnoise\n\
             5\t1\t1\t1\t1\t4\t240\t100\t10\t30\t95\t \n\
             5\t1\t1\t1\t1\t5\t-4\t100\t10\t30\t95\tout\n\
             broken row\n"
        );
        let words = parse(&table);
        assert_eq!(words.len(), 2);
        assert_eq!(
            (words[0].text.as_str(), words[0].top, words[0].bottom),
            ("Hello", 100.0, 130.0)
        );
        assert_eq!((words[1].text.as_str(), words[1].right), ("wörld", 210.0));
    }

    #[test]
    fn language_names_cannot_be_options() {
        assert!(is_language("eng") && is_language("chi_sim") && is_language("script/Latin"));
        assert!(!is_language("--psm") && !is_language("") && !is_language("a b"));
    }

    #[cfg(unix)]
    #[test]
    fn a_program_that_fails_or_hangs_is_an_error() {
        let shell = |script: &str| {
            command(Path::new("/bin/sh"))
                .args(["-c", script])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap()
        };
        let time = Duration::from_secs(20);
        let echo = finish(shell("cat"), Some(b"abc".repeat(100_000)), time).unwrap();
        assert_eq!(echo.len(), 300_000);
        assert!(finish(shell("exit 3"), None, time).is_err());
        let start = Instant::now();
        assert!(finish(shell("exec sleep 60"), None, Duration::from_millis(200)).is_err());
        assert!(start.elapsed() < Duration::from_secs(10));
    }
}
