//! Vídeos de la misma carpeta, para pasar al anterior o al siguiente.
//!
//! Sin dependencias de Windows. El orden es "natural", como el Explorador:
//! "capítulo 2" va antes que "capítulo 10".

use std::cmp::Ordering;
use std::path::{Path, PathBuf};

use crate::defaults::VIDEO_EXTS;

pub fn is_video(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| VIDEO_EXTS.iter().any(|v| v.eq_ignore_ascii_case(e)))
}

/// Compara nombres como el Explorador de Windows: sin distinguir mayúsculas
/// y con los números por su valor.
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (a.peek().copied(), b.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let take = |it: &mut std::iter::Peekable<std::str::Chars>| {
                    let mut s = String::new();
                    while let Some(c) = it.peek().copied().filter(char::is_ascii_digit) {
                        s.push(c);
                        it.next();
                    }
                    s
                };
                let (na, nb) = (take(&mut a), take(&mut b));
                let (ta, tb) = (na.trim_start_matches('0'), nb.trim_start_matches('0'));
                let ord = ta.len().cmp(&tb.len()).then_with(|| ta.cmp(tb)).then_with(|| na.len().cmp(&nb.len()));
                if ord != Ordering::Equal {
                    return ord;
                }
            }
            (Some(x), Some(y)) => {
                let ord = x.to_lowercase().cmp(y.to_lowercase());
                if ord != Ordering::Equal {
                    return ord;
                }
                a.next();
                b.next();
            }
        }
    }
}

/// Vídeo anterior y siguiente a `current` en su carpeta (sin dar la vuelta).
pub fn siblings(current: &Path) -> (Option<PathBuf>, Option<PathBuf>) {
    let Some(dir) = current.parent() else { return (None, None) };
    let Ok(entries) = std::fs::read_dir(dir) else { return (None, None) };
    let mut videos: Vec<PathBuf> = entries
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .map(|e| e.path())
        .filter(|p| is_video(p))
        .collect();
    let name = |p: &Path| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    videos.sort_by(|a, b| natural_cmp(&name(a), &name(b)));
    let cur = name(current);
    let Some(i) = videos.iter().position(|p| name(p).eq_ignore_ascii_case(&cur)) else { return (None, None) };
    let prev = i.checked_sub(1).map(|j| videos[j].clone());
    let next = videos.get(i + 1).cloned();
    (prev, next)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn orden_natural() {
        let mut v = vec!["Capítulo 10.mp4", "capítulo 2.mp4", "Capítulo 1.mp4", "a.mkv", "B.mov"];
        v.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(v, vec!["a.mkv", "B.mov", "Capítulo 1.mp4", "capítulo 2.mp4", "Capítulo 10.mp4"]);
    }

    #[test]
    fn anterior_y_siguiente() {
        let dir = std::env::temp_dir().join(format!("vidnamic-carpeta-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for f in ["ep1.mp4", "ep2.mkv", "ep10.mov", "notas.txt"] {
            std::fs::write(dir.join(f), b"").unwrap();
        }
        let (p, n) = siblings(&dir.join("ep2.mkv"));
        assert_eq!(p.unwrap().file_name().unwrap(), "ep1.mp4");
        assert_eq!(n.unwrap().file_name().unwrap(), "ep10.mov");
        let (p, n) = siblings(&dir.join("ep10.mov"));
        assert_eq!(p.unwrap().file_name().unwrap(), "ep2.mkv");
        assert!(n.is_none());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
