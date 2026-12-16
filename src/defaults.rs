//! Poner Vidnamic como reproductor predeterminado de todos los formatos de
//! vídeo con un solo clic.
//!
//! Windows guarda la app elegida para cada extensión en
//! `HKCU\...\Explorer\FileExts\.ext\UserChoice`, protegida con un hash para
//! que nadie la cambie a escondidas. Firefox hace lo mismo que aquí cuando
//! pulsas "Hacer predeterminado": calcular ese hash (algoritmo documentado
//! en su código, `WindowsUserChoice.cpp`) y escribir la elección. Solo se
//! hace cuando el usuario lo pide desde Ajustes. Si Windows no lo acepta, se
//! abre la página de Configuración como alternativa.

/// Extensiones de vídeo que registra el instalador (mismo orden y lista).
pub const VIDEO_EXTS: &[&str] = &[
    "mp4", "m4v", "mkv", "mk3d", "webm", "avi", "mov", "qt", "wmv", "flv", "mpg", "mpeg", "m2v", "ts", "m2t", "m2ts",
    "mts", "3gp", "3g2", "ogv", "ogm", "vob", "divx", "asf", "rm", "rmvb", "f4v", "hevc", "h265", "265", "h264",
    "264", "mxf", "y4m",
];

pub const PROG_ID: &str = "Vidnamic.Video";

/// Fecha UTC en el formato de SYSTEMTIME.
#[derive(Clone, Copy, Debug)]
pub struct Utc {
    pub year: u16,
    pub month: u16,
    pub day: u16,
    pub hour: u16,
    pub minute: u16,
}

/// FILETIME (intervalos de 100 ns desde 1601-01-01) con segundos a cero.
fn filetime(t: Utc) -> u64 {
    // Días desde 1601-01-01 (calendario gregoriano proléptico).
    let days_from_civil = |y: i64, m: i64, d: i64| {
        let y = if m <= 2 { y - 1 } else { y };
        let era = if y >= 0 { y } else { y - 399 } / 400;
        let yoe = y - era * 400;
        let mp = (m + 9) % 12;
        let doy = (153 * mp + 2) / 5 + d - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        era * 146_097 + doe - 719_468 // días desde 1970-01-01
    };
    let days = days_from_civil(t.year as i64, t.month as i64, t.day as i64) - days_from_civil(1601, 1, 1);
    let secs = days * 86_400 + t.hour as i64 * 3600 + t.minute as i64 * 60;
    secs as u64 * 10_000_000
}

/// Hash de UserChoice (ver `HashString` en WindowsUserChoice.cpp de Firefox).
pub fn user_choice_hash(ext: &str, sid: &str, prog_id: &str, t: Utc) -> String {
    let ft = filetime(t);
    let text = format!(
        "{ext}{sid}{prog_id}{:08x}{:08x}User Choice set via Windows User Experience {{D18B6DD5-6124-4341-9318-804003BAFA0B}}",
        (ft >> 32) as u32,
        ft as u32
    )
    .to_lowercase();
    let mut bytes: Vec<u8> = text.encode_utf16().chain(Some(0)).flat_map(|u| u.to_le_bytes()).collect();
    let md5 = {
        use md5::{Digest, Md5};
        let d = Md5::digest(&bytes);
        [u32::from_le_bytes([d[0], d[1], d[2], d[3]]), u32::from_le_bytes([d[4], d[5], d[6], d[7]])]
    };
    let blocks = bytes.len() / 8;
    bytes.truncate(blocks * 8);
    let c0 = [
        [md5[0] | 1, 0xCF98_B111, 0x8708_5B9F, 0x12CE_B96D, 0x257E_1D83],
        [md5[1] | 1, 0xA274_16F5, 0xD383_96FF, 0x7C93_2B89, 0xBFA4_9F69],
    ];
    let c1 = [
        [md5[0] | 1, 0xEF05_69FB, 0x689B_6B9F, 0x79F8_A395, 0xC3EF_EA97],
        [md5[1] | 1, 0xC317_13DB, 0xDDCD_1F0F, 0x59C3_AF2D, 0x35BD_1EC9],
    ];
    let swap = |v: u32| v.rotate_left(16);
    let (mut h0, mut h1, mut h0acc, mut h1acc) = (0u32, 0u32, 0u32, 0u32);
    for (k, chunk) in bytes.chunks_exact(4).enumerate() {
        let input = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        let (a, b) = (&c0[k % 2], &c1[k % 2]);
        h0 = h0.wrapping_add(input);
        h0 = h0.wrapping_mul(a[0]);
        h0 = swap(h0).wrapping_mul(a[1]);
        h0 = swap(h0).wrapping_mul(a[2]);
        h0 = swap(h0).wrapping_mul(a[3]);
        h0 = swap(h0).wrapping_mul(a[4]);
        h0acc = h0acc.wrapping_add(h0);

        h1 = h1.wrapping_add(input);
        h1 = swap(h1).wrapping_mul(b[1]).wrapping_add(h1.wrapping_mul(b[0]));
        h1 = (h1 >> 16).wrapping_mul(b[2]).wrapping_add(h1.wrapping_mul(b[3]));
        h1 = swap(h1).wrapping_mul(b[4]).wrapping_add(h1);
        h1acc = h1acc.wrapping_add(h1);
    }
    let mut out = Vec::with_capacity(8);
    out.extend_from_slice(&(h0 ^ h1).to_le_bytes());
    out.extend_from_slice(&(h0acc ^ h1acc).to_le_bytes());
    base64(&out)
}

fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::new();
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            if i <= c.len() {
                s.push(T[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                s.push('=');
            }
        }
    }
    s
}

#[cfg(windows)]
pub use imp::{count_defaults, make_default};

#[cfg(windows)]
mod imp {
    use super::*;
    use crate::win::wide;
    use windows_sys::Win32::Foundation::*;
    use windows_sys::Win32::Security::Authorization::ConvertSidToStringSidW;
    use windows_sys::Win32::Security::{GetTokenInformation, TokenUser, TOKEN_QUERY, TOKEN_USER};
    use windows_sys::Win32::System::Registry::*;
    use windows_sys::Win32::System::SystemInformation::GetSystemTime;
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    use windows_sys::Win32::UI::Shell::{
        AssocQueryStringW, SHChangeNotify, ASSOCF_NONE, ASSOCSTR_PROGID, SHCNE_ASSOCCHANGED, SHCNF_IDLIST,
    };

    fn user_sid() -> Option<String> {
        unsafe {
            let mut token = std::ptr::null_mut();
            if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
                return None;
            }
            let mut len = 0u32;
            GetTokenInformation(token, TokenUser, std::ptr::null_mut(), 0, &mut len);
            let mut buf = vec![0u8; len as usize];
            let ok = GetTokenInformation(token, TokenUser, buf.as_mut_ptr() as _, len, &mut len);
            CloseHandle(token);
            if ok == 0 {
                return None;
            }
            let user = &*(buf.as_ptr() as *const TOKEN_USER);
            let mut raw: windows_sys::core::PWSTR = std::ptr::null_mut();
            if ConvertSidToStringSidW(user.User.Sid, &mut raw) == 0 {
                return None;
            }
            let n = (0..).take_while(|&i| *raw.add(i) != 0).count();
            let s = String::from_utf16_lossy(std::slice::from_raw_parts(raw, n));
            LocalFree(raw as _);
            Some(s)
        }
    }

    fn now() -> (Utc, u16) {
        let mut st = unsafe { std::mem::zeroed() };
        unsafe { GetSystemTime(&mut st) };
        (
            Utc { year: st.wYear, month: st.wMonth, day: st.wDay, hour: st.wHour, minute: st.wMinute },
            st.wSecond,
        )
    }

    unsafe fn set_string(key: HKEY, name: &str, value: &str) -> bool {
        let (n, v) = (wide(name), wide(value));
        RegSetValueExW(key, n.as_ptr(), 0, REG_SZ, v.as_ptr() as *const u8, (v.len() * 2) as u32) == ERROR_SUCCESS
    }

    unsafe fn create(parent: HKEY, path: &str) -> Option<HKEY> {
        let p = wide(path);
        let mut key = std::ptr::null_mut();
        let r = RegCreateKeyExW(
            parent,
            p.as_ptr(),
            0,
            std::ptr::null(),
            0,
            KEY_READ | KEY_WRITE,
            std::ptr::null(),
            &mut key,
            std::ptr::null_mut(),
        );
        (r == ERROR_SUCCESS).then_some(key)
    }

    /// Para la versión portable: registrar el tipo de archivo apuntando a
    /// este .exe (el instalador ya lo hace).
    unsafe fn ensure_prog_id() {
        let Ok(exe) = std::env::current_exe() else { return };
        let exe = exe.to_string_lossy().into_owned();
        if let Some(k) = create(HKEY_CURRENT_USER, &format!("Software\\Classes\\{PROG_ID}\\shell\\open\\command")) {
            set_string(k, "", &format!("\"{exe}\" \"%1\""));
            RegCloseKey(k);
        }
        if let Some(k) = create(HKEY_CURRENT_USER, &format!("Software\\Classes\\{PROG_ID}\\DefaultIcon")) {
            set_string(k, "", &format!("{exe},0"));
            RegCloseKey(k);
        }
        for ext in VIDEO_EXTS {
            if let Some(k) = create(HKEY_CURRENT_USER, &format!("Software\\Classes\\.{ext}\\OpenWithProgids")) {
                let n = wide(PROG_ID);
                RegSetValueExW(k, n.as_ptr(), 0, REG_NONE, std::ptr::null(), 0);
                RegCloseKey(k);
            }
        }
    }

    unsafe fn set_one(ext: &str, sid: &str) -> bool {
        let dot = format!(".{ext}");
        let Some(assoc) = create(HKEY_CURRENT_USER, &format!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\FileExts\\{dot}"))
        else {
            return false;
        };
        // UserChoice es de solo lectura para el usuario, pero se puede borrar y recrear.
        let uc = wide("UserChoice");
        let r = RegDeleteKeyW(assoc, uc.as_ptr());
        if r != ERROR_SUCCESS && r != ERROR_FILE_NOT_FOUND {
            RegCloseKey(assoc);
            return false;
        }
        // El hash depende del minuto: no escribir justo al cambiar de minuto.
        let (mut t, sec) = now();
        if sec >= 58 {
            std::thread::sleep(std::time::Duration::from_secs(3));
            t = now().0;
        }
        let hash = user_choice_hash(&dot, sid, PROG_ID, t);
        let ok = match create(assoc, "UserChoice") {
            Some(k) => {
                let ok = set_string(k, "ProgId", PROG_ID) && set_string(k, "Hash", &hash);
                RegCloseKey(k);
                ok
            }
            None => false,
        };
        RegCloseKey(assoc);
        ok
    }

    /// ¿Qué programa abre de verdad esta extensión? (Windows valida el hash:
    /// si no lo acepta, aquí sale el programa anterior.)
    fn effective_prog_id(ext: &str) -> Option<String> {
        let dot = wide(format!(".{ext}"));
        let mut buf = [0u16; 256];
        let mut len = buf.len() as u32;
        let hr = unsafe {
            AssocQueryStringW(ASSOCF_NONE, ASSOCSTR_PROGID, dot.as_ptr(), std::ptr::null(), buf.as_mut_ptr(), &mut len)
        };
        if hr < 0 {
            return None;
        }
        let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        Some(String::from_utf16_lossy(&buf[..n]))
    }

    /// Cuántas extensiones abre ya Vidnamic.
    pub fn count_defaults() -> usize {
        VIDEO_EXTS.iter().filter(|e| effective_prog_id(e).is_some_and(|p| p.eq_ignore_ascii_case(PROG_ID))).count()
    }

    /// Asigna todos los formatos a Vidnamic y devuelve cuántos ha aceptado
    /// Windows de verdad. Las versiones más nuevas de Windows 11 usan otra
    /// protección (UserChoiceLatest) y entonces hay que confirmarlo en
    /// Configuración con un clic.
    pub fn make_default() -> usize {
        let Some(sid) = user_sid() else { return count_defaults() };
        unsafe {
            ensure_prog_id();
            for e in VIDEO_EXTS {
                set_one(e, &sid);
            }
            SHChangeNotify(SHCNE_ASSOCCHANGED as i32, SHCNF_IDLIST, std::ptr::null(), std::ptr::null());
        }
        count_defaults()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Vectores de prueba de Firefox (hashes que puso Windows 10 20H2).
    const SID: &str = "S-1-5-21-636376821-3290315252-1794850287-1001";

    fn t(day: u16, hour: u16, minute: u16) -> Utc {
        Utc { year: 2021, month: 4, day, hour, minute }
    }

    #[test]
    fn hash_como_windows() {
        assert_eq!(user_choice_hash("https", SID, "FirefoxURL-308046B0AF4A39CB", t(19, 23, 7)), "uzpIsMVyZ1g=");
        assert_eq!(user_choice_hash(".html", SID, "FirefoxHTML-308046B0AF4A39CB", t(19, 23, 7)), "7fjRtUPASlc=");
        assert_eq!(user_choice_hash("https", SID, "MSEdgeHTM", t(19, 23, 3)), "Fz0kA3Ymmps=");
        assert_eq!(user_choice_hash(".html", SID, "ChromeHTML", t(19, 23, 6)), "R5TD9LGJ5Xw=");
        assert_eq!(user_choice_hash(".html", SID, "FirefoxHTML-ÀBÇDË😀†", t(20, 0, 38)), "F3NsK3uNv5E=");
    }
}
