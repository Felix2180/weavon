//! The file system, the clock and the environment of sandboxed mode.
//!
//! In [`Mode::Sandboxed`](crate::Mode::Sandboxed) the Lua libraries `io`,
//! `os` and `package` are Lua code of `sandbox.rs`. That code calls the
//! operations of this module, and each operation calls the [`Host`] of the
//! conversion: a script reads, writes and loads only what the host permits
//! (ADR 30). No operation uses the file system, the environment or the
//! processes of this program directly.

use std::io;

use mlua::{Lua, MultiValue, Value, Variadic};
use weavon_core::{Context, Host, PathKind};

/// The C `errno` value and the C message of an error, as Lua shows them.
fn errno(error: &io::Error) -> (i64, String) {
    use io::ErrorKind as K;
    let (code, text) = match error.kind() {
        K::NotFound => (2, "No such file or directory"),
        K::PermissionDenied => (13, "Permission denied"),
        K::AlreadyExists => (17, "File exists"),
        K::NotADirectory => (20, "Not a directory"),
        K::IsADirectory => (21, "Is a directory"),
        K::InvalidInput | K::InvalidFilename => (22, "Invalid argument"),
        K::FileTooLarge => (27, "File too large"),
        K::DirectoryNotEmpty => (66, "Directory not empty"),
        K::Unsupported => (38, "Function not implemented"),
        _ => return (5, error.to_string()),
    };
    (code, text.to_owned())
}

/// The three results of a failed operation, as `io.open` gives them: nil,
/// the message with the path, and the error number.
fn failure(lua: &Lua, path: &str, error: &io::Error) -> mlua::Result<MultiValue> {
    let (code, text) = errno(error);
    let message = if path.is_empty() {
        text
    } else {
        format!("{path}: {text}")
    };
    Ok(MultiValue::from_iter([
        Value::Nil,
        Value::String(lua.create_string(message)?),
        Value::Integer(code),
    ]))
}

fn success(values: impl IntoIterator<Item = Value>) -> mlua::Result<MultiValue> {
    Ok(MultiValue::from_iter(values))
}

/// Returns argument `index` as text: a path, a name or a format.
fn text(arguments: &[Value], index: usize) -> Result<String, io::Error> {
    match arguments.get(index) {
        Some(Value::String(value)) => std::str::from_utf8(&value.as_bytes())
            .map(str::to_owned)
            .map_err(|_| io::Error::from(io::ErrorKind::InvalidInput)),
        _ => Err(io::Error::from(io::ErrorKind::InvalidInput)),
    }
}

fn integer(arguments: &[Value], index: usize) -> Option<i64> {
    match arguments.get(index) {
        Some(Value::Integer(value)) => Some(*value),
        Some(Value::Number(value)) if value.fract() == 0.0 => Some(*value as i64),
        _ => None,
    }
}

/// Runs one operation of the Lua code of sandboxed mode.
pub(crate) fn call(
    lua: &Lua,
    context: &mut Context,
    arguments: Variadic<Value>,
) -> mlua::Result<MultiValue> {
    let name = text(&arguments, 0).unwrap_or_default();
    let arguments = arguments.get(1..).unwrap_or_default();
    let path = text(arguments, 0);
    let max_read = read_limit(lua, context);
    let host = context.host();
    match name.as_str() {
        "read" => {
            let path = match path {
                Ok(path) => path,
                Err(error) => return failure(lua, "", &error),
            };
            match read(host, &path, max_read) {
                Ok(bytes) => success([Value::String(lua.create_string(bytes)?)]),
                Err(error) => failure(lua, &path, &error),
            }
        }
        "write" => {
            let path = match path {
                Ok(path) => path,
                Err(error) => return failure(lua, "", &error),
            };
            let contents = match arguments.get(1) {
                Some(Value::String(value)) => value.as_bytes().to_vec(),
                _ => Vec::new(),
            };
            match write(host, &path, &contents) {
                Ok(()) => success([Value::Boolean(true)]),
                Err(error) => failure(lua, &path, &error),
            }
        }
        "exists" => {
            let found = path.is_ok_and(|path| host.file_exists(&path));
            success([Value::Boolean(found)])
        }
        "remove" => {
            let path = match path {
                Ok(path) => path,
                Err(error) => return failure(lua, "", &error),
            };
            match remove(host, &path) {
                Ok(()) => success([Value::Boolean(true)]),
                Err(error) => failure(lua, &path, &error),
            }
        }
        "rename" => {
            let (from, to) = match (path, text(arguments, 1)) {
                (Ok(from), Ok(to)) => (from, to),
                (Err(error), _) | (_, Err(error)) => return failure(lua, "", &error),
            };
            match host.rename(&from, &to) {
                Ok(()) => success([Value::Boolean(true)]),
                Err(error) => failure(lua, &from, &error),
            }
        }
        "getenv" => {
            let value = match path {
                Ok(name) => host.environment_variable(&name),
                Err(_) => None,
            };
            match value {
                Some(value) => success([Value::String(lua.create_string(value.as_str())?)]),
                None => success([Value::Nil]),
            }
        }
        "time" => success([Value::Integer(host.current_time().unix_seconds)]),
        "clock" => {
            let time = host
                .processor_time()
                .ok()
                .or_else(crate::clock::processor_time)
                .unwrap_or_default();
            success([Value::Number(time.as_secs_f64())])
        }
        "mktime" => {
            let offset = i64::from(host.current_time().utc_offset_minutes) * 60;
            let fields: Vec<i64> = (0..6)
                .map(|index| integer(arguments, index).unwrap_or(0))
                .collect();
            match make_time(&fields, offset) {
                Some(seconds) => success([Value::Integer(seconds)]),
                None => success([Value::Nil]),
            }
        }
        "date" => date(lua, host, arguments),
        "tmpname" => match temporary_name(host) {
            Ok(path) => success([Value::String(lua.create_string(path)?)]),
            Err(error) => failure(lua, "", &error),
        },
        "stdout" | "stderr" => {
            use std::io::Write as _;
            let bytes = match arguments.first() {
                Some(Value::String(value)) => value.as_bytes().to_vec(),
                _ => Vec::new(),
            };
            // The same streams as the `print` of the base library.
            let result = if name == "stdout" {
                io::stdout().write_all(&bytes)
            } else {
                io::stderr().write_all(&bytes)
            };
            match result {
                Ok(()) => success([Value::Boolean(true)]),
                Err(error) => failure(lua, "", &error),
            }
        }
        other => Err(mlua::Error::runtime(format!(
            "internal error: unknown sandbox operation {other}"
        ))),
    }
}

/// The largest file that one read of a script loads: 32 MiB, half the
/// memory limit of the state and the input limit of the conversion, the
/// smallest of the three. The host allocates the bytes before the memory
/// limit of the state sees them, so the read needs its own limit.
pub(crate) const MAX_READ_BYTES: usize = 32 << 20;

/// Returns the read limit of the state for the conversion of `context`.
fn read_limit(lua: &Lua, context: &Context) -> usize {
    let memory = lua
        .app_data_ref::<crate::RuntimeLimits>()
        .and_then(|limits| limits.max_memory)
        .unwrap_or(64 << 20);
    let input = usize::try_from(context.limits.max_input_size).unwrap_or(usize::MAX);
    input.min(memory / 2).min(MAX_READ_BYTES)
}

/// Writes a regular (or not-yet-existing) file through the host. A
/// directory, a FIFO, and a device give an error before the host opens
/// them, so neither an explicit write nor a `__gc` finalizer can block
/// while Lua hooks are disabled.
fn write(host: &mut dyn Host, path: &str, contents: &[u8]) -> io::Result<()> {
    match host.path_kind(path, true) {
        Ok(PathKind::Directory) => return Err(io::Error::from(io::ErrorKind::IsADirectory)),
        Ok(PathKind::File) if !is_regular(host, path) => {
            return Err(io::Error::from(io::ErrorKind::InvalidInput));
        }
        Err(error)
            if !matches!(
                error.kind(),
                io::ErrorKind::NotFound
                    | io::ErrorKind::Unsupported
                    | io::ErrorKind::PermissionDenied
            ) =>
        {
            return Err(error);
        }
        _ => {}
    }
    host.write_file(path, contents)
}

/// Reads a regular file of at most `max_bytes` bytes through the host. A
/// directory, a FIFO and a device give an error before the host opens
/// them: a FIFO without a writer blocks the open, and a device can give
/// bytes without end.
fn read(host: &mut dyn Host, path: &str, max_bytes: usize) -> io::Result<Vec<u8>> {
    match host.path_kind(path, true) {
        Ok(PathKind::Directory) => return Err(io::Error::from(io::ErrorKind::IsADirectory)),
        Ok(PathKind::File) if !is_regular(host, path) => {
            return Err(io::Error::from(io::ErrorKind::InvalidInput));
        }
        _ => {}
    }
    host.read_file_limited(path, max_bytes)
}

/// Returns `true` only when the host confirms that the object at `path`
/// (following symbolic links) is a regular file, or when the host does not
/// implement `is_regular_file` (`Unsupported`). Any other error or non-regular
/// file returns `false` so writes and reads fail closed.
fn is_regular(host: &mut dyn Host, path: &str) -> bool {
    let target = match host.path_kind(path, false) {
        Ok(PathKind::SymbolicLink) => match host.canonical_path(path) {
            Ok(target) => target.to_string(),
            Err(_) => return false,
        },
        _ => path.to_owned(),
    };
    match host.is_regular_file(&target) {
        Ok(true) => true,
        Err(error) if error.kind() == io::ErrorKind::Unsupported => true,
        _ => false,
    }
}

/// Removes a file or an empty directory, as the C function `remove` does.
fn remove(host: &mut dyn Host, path: &str) -> io::Result<()> {
    match host.remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) => {
            if host.path_kind(path, false).ok() == Some(PathKind::Directory) {
                host.remove_directory(path, false)
            } else {
                Err(error)
            }
        }
    }
}

/// Makes a new empty file for `os.tmpname` in the temporary directory of
/// the host environment (`TMPDIR`, else `/tmp`), and returns its path.
fn temporary_name(host: &mut dyn Host) -> io::Result<String> {
    let directory = host
        .environment_variable("TMPDIR")
        .or_else(|| host.environment_variable("TEMP"))
        .or_else(|| host.environment_variable("TMP"))
        .map(|value| value.trim_end_matches(['/', '\\']).to_owned())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| {
            if cfg!(windows) {
                std::env::temp_dir()
                    .to_str()
                    .map(|s| s.trim_end_matches(['/', '\\']).to_owned())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "/tmp".to_owned())
            } else {
                "/tmp".to_owned()
            }
        });
    let mut last = io::Error::from(io::ErrorKind::AlreadyExists);
    for attempt in 0u32..100 {
        let random = host.random_bytes(4);
        let mut suffix: String = random.iter().map(|byte| format!("{byte:02x}")).collect();
        suffix.push_str(&format!("{attempt:02x}"));
        let path = format!("{directory}/lua_{suffix}");
        if host.file_exists(&path) {
            continue;
        }
        match host.write_file(&path, b"") {
            Ok(()) => return Ok(path),
            Err(error) => last = error,
        }
    }
    Err(last)
}

/// Returns the days from 1970-01-01 to a date of the proleptic Gregorian
/// calendar.
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year.rem_euclid(400);
    let month_index = (month + 9) % 12;
    let day_of_year = (153 * month_index + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

/// The seconds of `os.time` for the fields year, month, day, hour, minute
/// and second of local time, with `offset` seconds east of UTC. Fields
/// out of range carry over, as `mktime` does. `None` when the result does
/// not fit.
fn make_time(fields: &[i64], offset: i64) -> Option<i64> {
    let [year, month, day, hour, minute, second] = <[i64; 6]>::try_from(fields).ok()?;
    if year.unsigned_abs() > 1 << 40 || month.unsigned_abs() > 1 << 40 {
        return None;
    }
    let month_zero = month.checked_sub(1)?;
    let year = year.checked_add(month_zero.div_euclid(12))?;
    let month = month_zero.rem_euclid(12) + 1;
    let days = days_from_civil(year, month, 1).checked_add(day.checked_sub(1)?)?;
    days.checked_mul(86_400)?
        .checked_add(hour.checked_mul(3600)?)?
        .checked_add(minute.checked_mul(60)?)?
        .checked_add(second)?
        .checked_sub(offset)
}

/// The broken-down time of `os.date`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Tm {
    year: i64,
    month: u8,
    day: u8,
    hour: i64,
    minute: i64,
    second: i64,
    /// The day of the week, 0 for Sunday.
    weekday: i64,
    /// The day of the year, 0 for January 1.
    yearday: i64,
}

fn broken_down(seconds: i64) -> Tm {
    let days = seconds.div_euclid(86_400);
    let rest = seconds.rem_euclid(86_400);
    let (year, month, day) = weavon_core::shared::civil_date(days);
    Tm {
        year,
        month,
        day,
        hour: rest / 3600,
        minute: rest % 3600 / 60,
        second: rest % 60,
        weekday: (days + 4).rem_euclid(7),
        yearday: days - days_from_civil(year, 1, 1),
    }
}

const WEEKDAYS: &str = "Sunday Monday Tuesday Wednesday Thursday Friday Saturday";
pub(crate) const MONTHS: &str =
    "January February March April May June July August September October November December";

fn is_leap(year: i64) -> bool {
    year % 4 == 0 && (year % 100 != 0 || year % 400 == 0)
}

/// The ISO 8601 week-based year and week number of `tm`.
fn iso_week(tm: &Tm) -> (i64, i64) {
    let monday_weekday = (tm.weekday + 6) % 7;
    let week = (tm.yearday - monday_weekday + 10) / 7;
    if week < 1 {
        let previous = tm.year - 1;
        let days = if is_leap(previous) { 366 } else { 365 };
        let shifted = Tm {
            year: previous,
            yearday: tm.yearday + days,
            ..*tm
        };
        return (previous, (shifted.yearday - monday_weekday + 10) / 7);
    }
    let days = if is_leap(tm.year) { 366 } else { 365 };
    if week == 53 && tm.yearday - monday_weekday + 3 >= days {
        return (tm.year + 1, 1);
    }
    (tm.year, week)
}

/// Appends `value` as decimal digits, left-padded with `pad` to at least `width` characters.
#[inline(never)]
fn push_int(out: &mut String, value: i64, width: usize, pad: char) {
    let neg = value < 0;
    let mut n = value.unsigned_abs();
    let mut buf = [0u8; 20];
    let mut i = buf.len();
    loop {
        i -= 1;
        buf[i] = b'0' + (n % 10) as u8;
        n /= 10;
        if n == 0 {
            break;
        }
    }
    let digits = &buf[i..];
    let total = digits.len() + usize::from(neg);
    if neg && pad == '0' {
        out.push('-');
    }
    for _ in total..width {
        out.push(pad);
    }
    if neg && pad != '0' {
        out.push('-');
    }
    for &b in digits {
        out.push(char::from(b));
    }
}

/// Appends the C-locale `strftime` text of `format` for `tm`. Returns the
/// bad conversion specifier when `format` has one.
fn strftime(format: &str, tm: &Tm, offset: i64, out: &mut String) -> Result<(), String> {
    let mut chars = format.chars();
    while let Some(c) = chars.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        let Some(mut spec) = chars.next() else {
            return Err("%".to_owned());
        };
        if spec == 'E' || spec == 'O' {
            let modifier = spec;
            spec = chars.next().ok_or_else(|| format!("%{modifier}"))?;
            let permitted = if modifier == 'E' {
                "cCxXyY"
            } else {
                "deHImMSuUVwWy"
            };
            if !permitted.contains(spec) {
                return Err(format!("%{modifier}{spec}"));
            }
        }
        let compound = match spec {
            'c' => Some("%a %b %e %H:%M:%S %Y"),
            'D' | 'x' => Some("%m/%d/%y"),
            'F' => Some("%Y-%m-%d"),
            'r' => Some("%I:%M:%S %p"),
            'R' => Some("%H:%M"),
            'T' | 'X' => Some("%H:%M:%S"),
            _ => None,
        };
        if let Some(sub) = compound {
            strftime(sub, tm, offset, out)?;
            continue;
        }
        let hour12 = if tm.hour % 12 == 0 { 12 } else { tm.hour % 12 };
        let weekday = WEEKDAYS
            .split(' ')
            .nth(usize::try_from(tm.weekday).unwrap_or(0))
            .unwrap_or_default();
        let month = MONTHS
            .split(' ')
            .nth(usize::from(tm.month).saturating_sub(1))
            .unwrap_or_default();
        match spec {
            'a' => out.push_str(weekday.get(..3).unwrap_or_default()),
            'A' => out.push_str(weekday),
            'b' | 'h' => out.push_str(month.get(..3).unwrap_or_default()),
            'B' => out.push_str(month),
            'C' => push_int(out, tm.year.div_euclid(100), 2, '0'),
            'd' => push_int(out, i64::from(tm.day), 2, '0'),
            'e' => push_int(out, i64::from(tm.day), 2, ' '),
            'g' => push_int(out, iso_week(tm).0.rem_euclid(100), 2, '0'),
            'G' => push_int(out, iso_week(tm).0, 0, '0'),
            'H' => push_int(out, tm.hour, 2, '0'),
            'I' => push_int(out, hour12, 2, '0'),
            'j' => push_int(out, tm.yearday + 1, 3, '0'),
            'm' => push_int(out, i64::from(tm.month), 2, '0'),
            'M' => push_int(out, tm.minute, 2, '0'),
            'n' => out.push('\n'),
            'p' => out.push_str(if tm.hour < 12 { "AM" } else { "PM" }),
            'S' => push_int(out, tm.second, 2, '0'),
            't' => out.push('\t'),
            'u' => push_int(out, if tm.weekday == 0 { 7 } else { tm.weekday }, 0, '0'),
            'U' => push_int(out, (tm.yearday + 7 - tm.weekday) / 7, 2, '0'),
            'V' => push_int(out, iso_week(tm).1, 2, '0'),
            'w' => push_int(out, tm.weekday, 0, '0'),
            'W' => push_int(out, (tm.yearday + 7 - (tm.weekday + 6) % 7) / 7, 2, '0'),
            'y' => push_int(out, tm.year.rem_euclid(100), 2, '0'),
            'Y' => push_int(out, tm.year, 0, '0'),
            'z' => {
                out.push(if offset < 0 { '-' } else { '+' });
                let minutes = offset.abs() / 60;
                push_int(out, minutes / 60, 2, '0');
                push_int(out, minutes % 60, 2, '0');
            }
            'Z' => {
                if offset == 0 {
                    out.push_str("GMT");
                }
            }
            '%' => out.push('%'),
            other => return Err(format!("%{other}")),
        }
    }
    Ok(())
}

/// `os.date(format, time)`: the arguments are the format and the time.
fn date(lua: &Lua, host: &mut dyn Host, arguments: &[Value]) -> mlua::Result<MultiValue> {
    let now = host.current_time();
    let format = text(arguments, 0).unwrap_or_else(|_| "%c".to_owned());
    let seconds = integer(arguments, 1).unwrap_or(now.unix_seconds);
    let (format, offset) = match format.strip_prefix('!') {
        Some(rest) => (rest, 0),
        None => (format.as_str(), i64::from(now.utc_offset_minutes) * 60),
    };
    let tm = broken_down(seconds.saturating_add(offset));
    if format.starts_with("*t") {
        let table = lua.create_table()?;
        for (key, value) in [
            ("year", Value::Integer(tm.year)),
            ("month", Value::Integer(i64::from(tm.month))),
            ("day", Value::Integer(i64::from(tm.day))),
            ("hour", Value::Integer(tm.hour)),
            ("min", Value::Integer(tm.minute)),
            ("sec", Value::Integer(tm.second)),
            ("wday", Value::Integer(tm.weekday + 1)),
            ("yday", Value::Integer(tm.yearday + 1)),
            ("isdst", Value::Boolean(false)),
        ] {
            crate::push::set_value(&table, key, value)?;
        }
        return success([Value::Table(table)]);
    }
    let mut out = String::new();
    match strftime(format, &tm, offset, &mut out) {
        Ok(()) => success([Value::String(lua.create_string(out)?)]),
        Err(specifier) => Err(mlua::Error::runtime(format!(
            "bad argument #1 to 'date' (invalid conversion specifier '{specifier}')"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn format(spec: &str, seconds: i64) -> String {
        let mut out = String::new();
        strftime(spec, &broken_down(seconds), 0, &mut out).unwrap_or_default();
        out
    }

    #[test]
    fn dates_use_the_c_locale_forms() {
        // 2026-12-03 23:43:07 UTC was a Thursday, day 337 of the year.
        let time = 1_796_341_387;
        assert_eq!(format("%c", time), "Thu Dec  3 23:43:07 2026");
        assert_eq!(format("%Y-%m-%d %H:%M:%S", time), "2026-12-03 23:43:07");
        assert_eq!(
            format("%x %X %p %j %u %w %a %A %b %B", time),
            "12/03/26 23:43:07 PM 337 4 4 Thu Thursday Dec December"
        );
        assert_eq!(
            format("%G-W%V %U %W %z %Z %%", time),
            "2026-W49 48 48 +0000 GMT %"
        );
        assert_eq!(format("%G %V", 1_609_459_200), "2020 53");
        assert_eq!(format("%F %T", 0), "1970-01-01 00:00:00");
        assert_eq!(format("%F", -86_400), "1969-12-31");
        let mut out = String::new();
        assert_eq!(
            strftime("%Q", &broken_down(0), 0, &mut out),
            Err("%Q".to_owned())
        );
        assert_eq!(
            strftime("%Ez", &broken_down(0), 0, &mut out),
            Err("%Ez".to_owned())
        );
    }

    #[test]
    fn os_time_fields_carry_over_as_mktime_does() {
        assert_eq!(make_time(&[1970, 1, 1, 0, 0, 0], 0), Some(0));
        assert_eq!(make_time(&[2026, 12, 3, 23, 43, 7], 0), Some(1_796_341_387));
        assert_eq!(
            make_time(&[2026, 13, 1, 0, 0, 0], 0),
            make_time(&[2027, 1, 1, 0, 0, 0], 0)
        );
        assert_eq!(
            make_time(&[2026, 3, 0, 0, 0, 0], 0),
            make_time(&[2026, 2, 28, 0, 0, 0], 0)
        );
        assert_eq!(make_time(&[1970, 1, 1, 1, 0, 0], 3600), Some(0));
        assert_eq!(make_time(&[i64::MAX, 1, 1, 0, 0, 0], 0), None);
    }
}
