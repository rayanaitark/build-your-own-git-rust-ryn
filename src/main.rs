use std::env;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use std::fmt::Write as FmtWrite;

use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use flate2::Compression;
use sha1::{Digest, Sha1};

fn main() {
    let mut args = env::args().skip(1);
    let cmd = args.next().unwrap_or_default();

    if cmd.is_empty() {
        eprintln!("no command");
        std::process::exit(1);
    }

    let result = match cmd.as_str() {
        "init" => cmd_init(),
        "cat-file" => {
            let flag = args.next().unwrap_or_default();
            let sha = args.next().unwrap_or_default();
            if flag != "-p" || sha.is_empty() {
                eprintln!("usage: cat-file -p <sha>");
                std::process::exit(1);
            }
            cmd_cat_file(&sha)
        }
        "hash-object" => {
            let flag = args.next().unwrap_or_default();
            let path = args.next().unwrap_or_default();
            if flag != "-w" || path.is_empty() {
                eprintln!("usage: hash-object -w <file>");
                std::process::exit(1);
            }
            cmd_hash_object(&path)
        }
        "ls-tree" => {
            let flag = args.next().unwrap_or_default();
            let sha = args.next().unwrap_or_default();
            if flag != "--name-only" || sha.is_empty() {
                eprintln!("usage: ls-tree --name-only <sha>");
                std::process::exit(1);
            }
            cmd_ls_tree(&sha)
        }
        "write-tree" => cmd_write_tree(),
        "commit-tree" => {
            let tree_sha = args.next().unwrap_or_default();
            if tree_sha.is_empty() {
                eprintln!("usage: commit-tree <tree_sha> -p <parent_sha> -m <msg>");
                std::process::exit(1);
            }

            let mut parent = String::new();
            let mut msg = String::new();

            while let Some(tok) = args.next() {
                match tok.as_str() {
                    "-p" => {
                        parent = args.next().unwrap_or_default();
                    }
                    "-m" => {
                        msg = args.next().unwrap_or_default();
                    }
                    _ => {}
                }
            }

            if parent.is_empty() || msg.is_empty() {
                eprintln!("usage: commit-tree <tree_sha> -p <parent_sha> -m <msg>");
                std::process::exit(1);
            }

            cmd_commit_tree(&tree_sha, &parent, &msg)
        }
        _ => {
            eprintln!("unknown command: {}", cmd);
            std::process::exit(1);
        }
    };

    if let Err(e) = result {
        eprintln!("error: {}", e);
        std::process::exit(1);
    }
}

// crée .git, .git/objects, .git/refs, HEAD
fn cmd_init() -> io::Result<()> {
    let git = git_dir();
    fs::create_dir_all(git.join("objects"))?;
    fs::create_dir_all(git.join("refs"))?;
    let mut head = File::create(git.join("HEAD"))?;
    head.write_all(b"ref: refs/heads/main\n")?;
    Ok(())
}

fn cmd_cat_file(sha: &str) -> io::Result<()> {
    let path = object_path(sha);
    let file = File::open(path)?;
    let mut decoder = ZlibDecoder::new(file);
    let mut data = Vec::new();
    decoder.read_to_end(&mut data)?;

    let null_pos = data
        .iter()
        .position(|&b| b == 0)
        .ok_or_else(|| io::Error::new(io::ErrorKind::Other, "invalid object"))?;

    let content = &data[null_pos + 1..];
    let s = String::from_utf8_lossy(content);
    print!("{}", s);
    Ok(())
}

fn cmd_hash_object(path: &str) -> io::Result<()> {
    let data = fs::read(path)?;
    let sha = write_object("blob", &data)?;
    println!("{}", sha);
    Ok(())
}

fn cmd_ls_tree(sha: &str) -> io::Result<()> {
    let path = object_path(sha);
    let file = File::open(path)?;
    let mut decoder = ZlibDecoder::new(file);
    let mut data = Vec::new();
    decoder.read_to_end(&mut data)?;

    let null_pos = data
        .iter()
        .position(|&b| b == 0)
        .ok_or_else(|| io::Error::new(io::ErrorKind::Other, "invalid tree object"))?;

    let mut i = null_pos + 1;
    let mut names = Vec::new();

    while i < data.len() {
        // mode jusqu'à l'espace
        let mode_start = i;
        while i < data.len() && data[i] != b' ' {
            i += 1;
        }
        if i >= data.len() {
            break;
        }
        let _mode = &data[mode_start..i];
        i += 1; // espace

        // nom jusqu'au byte nul
        let name_start = i;
        while i < data.len() && data[i] != 0 {
            i += 1;
        }
        let name = String::from_utf8(data[name_start..i].to_vec())
            .map_err(|e| io::Error::new(io::ErrorKind::Other, e))?;
        i += 1; // nul

        // sha brut (20 octets)
        if i + 20 > data.len() {
            break;
        }
        i += 20;

        names.push(name);
    }

    for name in names {
        println!("{}", name);
    }

    Ok(())
}

fn cmd_write_tree() -> io::Result<()> {
    let cwd = env::current_dir()?;
    let sha = write_tree_dir(&cwd)?;
    println!("{}", sha);
    Ok(())
}

fn cmd_commit_tree(tree_sha: &str, parent_sha: &str, msg: &str) -> io::Result<()> {
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64;

    let name = "test author";
    let email = "test@example.com";

    let body = format!(
        "tree {tree}\nparent {parent}\nauthor {name} <{email}> {ts} +0000\ncommitter {name} <{email}> {ts} +0000\n\n{msg}\n",
        tree = tree_sha,
        parent = parent_sha,
        name = name,
        email = email,
        ts = timestamp,
        msg = msg
    );

    let sha = write_object("commit", body.as_bytes())?;
    println!("{}", sha);
    Ok(())
}

fn git_dir() -> PathBuf {
    env::current_dir().unwrap().join(".git")
}

fn object_path(sha: &str) -> PathBuf {
    let (dir, file) = sha.split_at(2);
    git_dir().join("objects").join(dir).join(file)
}

// écrit un objet git (blob, tree, commit)
fn write_object(kind: &str, body: &[u8]) -> io::Result<String> {
    let header = format!("{kind} {}\0", body.len());
    let mut full = Vec::with_capacity(header.len() + body.len());
    full.extend_from_slice(header.as_bytes());
    full.extend_from_slice(body);

    let mut hasher = Sha1::new();
    hasher.update(&full);
    let hash_bytes = hasher.finalize();
    let sha_hex = hex_encode(&hash_bytes);

    let path = object_path(&sha_hex);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let file = File::create(path)?;
    let mut encoder = ZlibEncoder::new(file, Compression::default());
    encoder.write_all(&full)?;
    encoder.finish()?;

    Ok(sha_hex)
}

fn hex_encode(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        write!(&mut s, "{:02x}", b).unwrap();
    }
    s
}

struct TreeEntry {
    mode: String,
    name: String,
    sha_raw: Vec<u8>,
}

fn write_tree_dir(dir: &Path) -> io::Result<String> {
    let mut entries: Vec<TreeEntry> = Vec::new();

    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name_os = entry.file_name();
        let name = match name_os.to_str() {
            Some(n) => n.to_string(),
            None => continue,
        };

        if name == ".git" {
            continue;
        }

        let path = entry.path();
        let file_type = entry.file_type()?;

        if file_type.is_dir() {
            let sha = write_tree_dir(&path)?;
            let sha_raw = hex_to_bytes(&sha)?;
            entries.push(TreeEntry {
                mode: "40000".to_string(),
                name,
                sha_raw,
            });
        } else if file_type.is_file() {
            let data = fs::read(&path)?;
            let sha = write_object("blob", &data)?;
            let sha_raw = hex_to_bytes(&sha)?;
            entries.push(TreeEntry {
                mode: "100644".to_string(),
                name,
                sha_raw,
            });
        }
    }

    // git trie par nom dans les trees
    entries.sort_by(|a, b| a.name.cmp(&b.name));

    let mut body = Vec::new();
    for e in entries {
        body.extend_from_slice(format!("{} {}\0", e.mode, e.name).as_bytes());
        body.extend_from_slice(&e.sha_raw);
    }

    let sha = write_object("tree", &body)?;
    Ok(sha)
}

fn hex_to_bytes(s: &str) -> io::Result<Vec<u8>> {
    if s.len() % 2 != 0 {
        return Err(io::Error::new(
            io::ErrorKind::Other,
            "invalid hex length",
        ));
    }

    let mut out = Vec::with_capacity(s.len() / 2);
    let chars: Vec<char> = s.chars().collect();

    for i in (0..chars.len()).step_by(2) {
        let hi = chars[i]
            .to_digit(16)
            .ok_or_else(|| io::Error::new(io::ErrorKind::Other, "invalid hex"))?;
        let lo = chars[i + 1]
            .to_digit(16)
            .ok_or_else(|| io::Error::new(io::ErrorKind::Other, "invalid hex"))?;
        out.push(((hi << 4) | lo) as u8);
    }

    Ok(out)
}
