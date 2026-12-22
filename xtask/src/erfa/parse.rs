//! Minimal deterministic parser for the C initializer tables vendored in
//! `data/erfa/`.
//!
//! Only brace-enclosed initializers made of decimal numbers and nested lists
//! are accepted. Numbers are kept as decimal strings until they are converted
//! once with Rust's locale-independent `f64`/`i64` parsers.

/// Number of `fairhd` terms in `dtdb.c`.
pub const DTDB_TERM_COUNT: usize = 787;
/// Number of terms in `nut00b.c`.
pub const NUT00B_TERM_COUNT: usize = 77;
/// Number of luni-solar terms in `nut00a.c` `xls[]`.
pub const NUT00A_LUNISOLAR_COUNT: usize = 678;
/// Number of planetary terms in `nut00a.c` `xpl[]`.
pub const NUT00A_PLANETARY_COUNT: usize = 687;
/// Number of entries in `dat.c` `_changes[]`.
pub const IERS_LEAP_ENTRY_COUNT: usize = 42;
/// Number of pre-1972 drift entries in `dat.c` `drift[][]`.
pub const IERS_DRIFT_COUNT: usize = 14;
/// Number of terms in each `s06.c` series (`s0`..`s4`).
pub const S06_GROUP_COUNTS: [usize; 5] = [33, 3, 25, 4, 1];
/// Number of polynomial coefficients in `s06.c` `sp[]`.
pub const S06_SP_COUNT: usize = 6;

/// ERFA `DAS2R` from `erfam.h` (radians per arcsecond), used to turn the
/// `ERFA_DMAS2R` factors in `nut00b.c` into radians.
const ERFA_DAS2R: f64 = 4.848_136_811_095_36e-6;

/// A parsed `dat.c` leap-second entry (`LeapEntry` in the generated table).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LeapEntry {
    /// Effective UTC day (MJD at 0h).
    pub mjd: i64,
    /// Reference MJD for `offset_at_ref`.
    pub ref_mjd: i64,
    /// TAI-UTC at `ref_mjd`, seconds (ERFA `delat`).
    pub offset_at_ref: f64,
    /// Drift rate in seconds per day.
    pub rate_per_day: f64,
}

/// A parsed `dtdb.c` Fairhead-Bretagnon term.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DtdbTerm {
    /// Amplitude in seconds.
    pub amp_s: f64,
    /// Frequency in radians per Julian millennium.
    pub freq_rad_per_millennium: f64,
    /// Phase in radians.
    pub phase_rad: f64,
}

/// A parsed `nut00b.c` luni-solar nutation term.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Nut00bTerm {
    /// Coefficient of `l`.
    pub nl: i8,
    /// Coefficient of `l'`.
    pub nlp: i8,
    /// Coefficient of `F`.
    pub nf: i8,
    /// Coefficient of `D`.
    pub nd: i8,
    /// Coefficient of `Om`.
    pub nom: i8,
    /// Longitude `sin` coefficient.
    pub ps: f64,
    /// Longitude `t*sin` coefficient.
    pub pst: f64,
    /// Longitude `cos` coefficient.
    pub pc: f64,
    /// Obliquity `cos` coefficient.
    pub ec: f64,
    /// Obliquity `t*cos` coefficient.
    pub ect: f64,
    /// Obliquity `sin` coefficient.
    pub es: f64,
}

/// Parsed `nut00b.c` data: 77 luni-solar terms plus fixed planetary offsets.
#[derive(Clone, Debug, PartialEq)]
pub struct Nut00bTables {
    /// Luni-solar terms in source order.
    pub terms: Vec<Nut00bTerm>,
    /// `DPPLAN = -0.135 * ERFA_DMAS2R`, radians.
    pub dpplan: f64,
    /// `DEPLAN = 0.388 * ERFA_DMAS2R`, radians.
    pub deplan: f64,
}

/// A parsed `nut00a.c` luni-solar nutation term.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Nut00aTerm {
    /// Coefficient of `l`.
    pub nl: i8,
    /// Coefficient of `l'`.
    pub nlp: i8,
    /// Coefficient of `F`.
    pub nf: i8,
    /// Coefficient of `D`.
    pub nd: i8,
    /// Coefficient of `Om`.
    pub nom: i8,
    /// Longitude `sin` coefficient.
    pub sp: f64,
    /// Longitude `t*sin` coefficient.
    pub spt: f64,
    /// Longitude `cos` coefficient.
    pub cp: f64,
    /// Obliquity `cos` coefficient.
    pub ce: f64,
    /// Obliquity `t*cos` coefficient.
    pub cet: f64,
    /// Obliquity `sin` coefficient.
    pub se: f64,
}

/// A parsed `nut00a.c` planetary nutation term.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Nut00aPlanetTerm {
    /// Coefficients of `l, F, D, Om` (MHB2000 planetary arguments).
    pub nl: i8,
    /// Coefficient of `F`.
    pub nf: i8,
    /// Coefficient of `D`.
    pub nd: i8,
    /// Coefficient of `Om`.
    pub nom: i8,
    /// Coefficient of Mercury mean longitude.
    pub nme: i8,
    /// Coefficient of Venus mean longitude.
    pub nve: i8,
    /// Coefficient of Earth mean longitude.
    pub nea: i8,
    /// Coefficient of Mars mean longitude.
    pub nma: i8,
    /// Coefficient of Jupiter mean longitude.
    pub nju: i8,
    /// Coefficient of Saturn mean longitude.
    pub nsa: i8,
    /// Coefficient of Uranus mean longitude.
    pub nur: i8,
    /// Coefficient of Neptune mean longitude.
    pub nne: i8,
    /// Coefficient of general precession in longitude.
    pub npa: i8,
    /// Longitude `sin` coefficient in 0.1 microarcseconds.
    pub sp: i16,
    /// Longitude `cos` coefficient in 0.1 microarcseconds.
    pub cp: i16,
    /// Obliquity `sin` coefficient in 0.1 microarcseconds.
    pub se: i16,
    /// Obliquity `cos` coefficient in 0.1 microarcseconds.
    pub ce: i16,
}

/// Parsed `nut00a.c` data: 678 luni-solar and 687 planetary terms.
#[derive(Clone, Debug, PartialEq)]
pub struct Nut00aTables {
    /// Luni-solar terms (`xls[]`) in source order.
    pub lunisolar: Vec<Nut00aTerm>,
    /// Planetary terms (`xpl[]`) in source order.
    pub planetary: Vec<Nut00aPlanetTerm>,
}

/// A parsed `s06.c` term.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct S06Term {
    /// Coefficients of `l, l', F, D, Om, LVe, LE, pA`.
    pub nfa: [i8; 8],
    /// Sine coefficient (arcseconds, `e-6` already included).
    pub s: f64,
    /// Cosine coefficient (arcseconds, `e-6` already included).
    pub c: f64,
}

/// Parsed `s06.c` data.
#[derive(Clone, Debug, PartialEq)]
pub struct S06Tables {
    /// Polynomial coefficients `sp[0..=5]` in arcseconds.
    pub sp: [f64; S06_SP_COUNT],
    /// Terms of order `t^0`.
    pub s0: Vec<S06Term>,
    /// Terms of order `t^1`.
    pub s1: Vec<S06Term>,
    /// Terms of order `t^2`.
    pub s2: Vec<S06Term>,
    /// Terms of order `t^3`.
    pub s3: Vec<S06Term>,
    /// Terms of order `t^4`.
    pub s4: Vec<S06Term>,
}

#[derive(Clone, Debug, PartialEq)]
enum Token {
    Ident(String),
    Number(String),
    LBrace,
    RBrace,
    LBracket,
    RBracket,
    Comma,
    Equals,
    Semicolon,
    Punct(char),
}

#[derive(Clone, Debug, PartialEq)]
enum CValue {
    Number(String),
    List(Vec<CValue>),
}

fn tokenize(source: &str) -> Result<Vec<Token>, String> {
    let bytes = source.as_bytes();
    let mut tokens = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        let byte = bytes[index];
        if byte.is_ascii_whitespace() {
            index += 1;
            continue;
        }
        if byte == b'/' && bytes.get(index + 1) == Some(&b'*') {
            index += 2;
            loop {
                if index + 1 >= bytes.len() {
                    return Err("unterminated block comment".to_string());
                }
                if bytes[index] == b'*' && bytes[index + 1] == b'/' {
                    index += 2;
                    break;
                }
                index += 1;
            }
            continue;
        }
        if byte == b'/' && bytes.get(index + 1) == Some(&b'/') {
            index += 2;
            while index < bytes.len() && bytes[index] != b'\n' {
                index += 1;
            }
            continue;
        }
        let token = match byte {
            b'{' => {
                index += 1;
                Token::LBrace
            }
            b'}' => {
                index += 1;
                Token::RBrace
            }
            b'[' => {
                index += 1;
                Token::LBracket
            }
            b']' => {
                index += 1;
                Token::RBracket
            }
            b',' => {
                index += 1;
                Token::Comma
            }
            b'=' => {
                index += 1;
                Token::Equals
            }
            b';' => {
                index += 1;
                Token::Semicolon
            }
            b'a'..=b'z' | b'A'..=b'Z' | b'_' => {
                let start = index;
                index += 1;
                while index < bytes.len()
                    && (bytes[index].is_ascii_alphanumeric() || bytes[index] == b'_')
                {
                    index += 1;
                }
                Token::Ident(source[start..index].to_string())
            }
            b'0'..=b'9' | b'.'
                if byte.is_ascii_digit()
                    || bytes.get(index + 1).is_some_and(u8::is_ascii_digit) =>
            {
                let start = index;
                while index < bytes.len() && bytes[index].is_ascii_digit() {
                    index += 1;
                }
                if index < bytes.len() && bytes[index] == b'.' {
                    index += 1;
                    while index < bytes.len() && bytes[index].is_ascii_digit() {
                        index += 1;
                    }
                }
                if index < bytes.len() && matches!(bytes[index], b'e' | b'E') {
                    let mut end = index + 1;
                    if end < bytes.len() && matches!(bytes[end], b'+' | b'-') {
                        end += 1;
                    }
                    if end < bytes.len() && bytes[end].is_ascii_digit() {
                        index = end;
                        while index < bytes.len() && bytes[index].is_ascii_digit() {
                            index += 1;
                        }
                    }
                }
                if index < bytes.len() && matches!(bytes[index], b'f' | b'F') {
                    index += 1;
                }
                Token::Number(source[start..index].to_string())
            }
            other => {
                index += 1;
                Token::Punct(other as char)
            }
        };
        tokens.push(token);
    }
    Ok(tokens)
}

fn parse_value(tokens: &[Token], position: &mut usize, context: &str) -> Result<CValue, String> {
    let Some(token) = tokens.get(*position) else {
        return Err(format!("{context}: unexpected end of initializer"));
    };
    match token {
        Token::LBrace => parse_list(tokens, position, context),
        Token::Number(text) => {
            *position += 1;
            Ok(CValue::Number(text.clone()))
        }
        Token::Punct('+') | Token::Punct('-') => {
            let sign = if token == &Token::Punct('-') {
                '-'
            } else {
                '+'
            };
            *position += 1;
            match tokens.get(*position) {
                Some(Token::Number(text)) => {
                    *position += 1;
                    Ok(CValue::Number(format!("{sign}{text}")))
                }
                _ => Err(format!("{context}: expected number after sign")),
            }
        }
        other => Err(format!(
            "{context}: unexpected token {other:?} in initializer"
        )),
    }
}

fn parse_list(tokens: &[Token], position: &mut usize, context: &str) -> Result<CValue, String> {
    if tokens.get(*position) != Some(&Token::LBrace) {
        return Err(format!("{context}: expected '{{'"));
    }
    *position += 1;
    let mut values = Vec::new();
    if tokens.get(*position) == Some(&Token::RBrace) {
        *position += 1;
        return Ok(CValue::List(values));
    }
    loop {
        values.push(parse_value(tokens, position, context)?);
        match tokens.get(*position) {
            Some(Token::Comma) => {
                *position += 1;
                if tokens.get(*position) == Some(&Token::RBrace) {
                    *position += 1;
                    break;
                }
            }
            Some(Token::RBrace) => {
                *position += 1;
                break;
            }
            Some(other) => {
                return Err(format!(
                    "{context}: expected ',' or '}}' after initializer element, found {other:?}"
                ));
            }
            None => return Err(format!("{context}: unterminated initializer list")),
        }
    }
    Ok(CValue::List(values))
}

fn find_initializer(tokens: &[Token], name: &str, context: &str) -> Result<CValue, String> {
    let mut found: Option<CValue> = None;
    for index in 0..tokens.len() {
        let Token::Ident(identifier) = &tokens[index] else {
            continue;
        };
        if identifier != name {
            continue;
        }
        let mut cursor = index + 1;
        while tokens.get(cursor) == Some(&Token::LBracket) {
            let mut depth = 0_usize;
            loop {
                match tokens.get(cursor) {
                    Some(Token::LBracket) => {
                        depth += 1;
                        cursor += 1;
                    }
                    Some(Token::RBracket) => {
                        depth -= 1;
                        cursor += 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    Some(_) => cursor += 1,
                    None => {
                        return Err(format!(
                            "{context}: unterminated array subscript for '{name}'"
                        ));
                    }
                }
            }
        }
        if tokens.get(cursor) != Some(&Token::Equals)
            || tokens.get(cursor + 1) != Some(&Token::LBrace)
        {
            continue;
        }
        if found.is_some() {
            return Err(format!("{context}: multiple initializers named '{name}'"));
        }
        let mut position = cursor + 1;
        found = Some(parse_value(
            tokens,
            &mut position,
            &format!("{context} {name}"),
        )?);
    }
    found.ok_or_else(|| format!("{context}: initializer for '{name}' not found"))
}

fn parse_dmas2r_offset(tokens: &[Token], name: &str, context: &str) -> Result<f64, String> {
    for index in 0..tokens.len() {
        let Token::Ident(identifier) = &tokens[index] else {
            continue;
        };
        if identifier != name || tokens.get(index + 1) != Some(&Token::Equals) {
            continue;
        }
        let mut cursor = index + 2;
        let sign = match tokens.get(cursor) {
            Some(Token::Punct('-')) => {
                cursor += 1;
                -1.0
            }
            Some(Token::Punct('+')) => {
                cursor += 1;
                1.0
            }
            _ => 1.0,
        };
        let Some(Token::Number(factor_text)) = tokens.get(cursor) else {
            return Err(format!("{context}: expected numeric factor in '{name}'"));
        };
        let factor = parse_decimal(factor_text, &format!("{context} {name}"))?;
        cursor += 1;
        if tokens.get(cursor) != Some(&Token::Punct('*')) {
            return Err(format!("{context}: expected '*' in '{name}'"));
        }
        cursor += 1;
        match tokens.get(cursor) {
            Some(Token::Ident(unit)) if unit == "ERFA_DMAS2R" => {
                return Ok((sign * factor) * (ERFA_DAS2R / 1e3));
            }
            _ => {
                return Err(format!("{context}: expected ERFA_DMAS2R in '{name}'"));
            }
        }
    }
    Err(format!("{context}: definition for '{name}' not found"))
}

fn parse_decimal(text: &str, context: &str) -> Result<f64, String> {
    let unsigned = text.strip_prefix('+').unwrap_or(text);
    let normalized = unsigned
        .strip_suffix('f')
        .or_else(|| unsigned.strip_suffix('F'))
        .unwrap_or(unsigned);
    normalized
        .parse::<f64>()
        .map_err(|error| format!("{context}: invalid f64 '{text}': {error}"))
}

fn parse_f64(value: &CValue, context: &str) -> Result<f64, String> {
    match value {
        CValue::Number(text) => parse_decimal(text, context),
        CValue::List(_) => Err(format!("{context}: expected number, found list")),
    }
}

fn parse_i64(value: &CValue, context: &str) -> Result<i64, String> {
    match value {
        CValue::Number(text) => {
            let normalized = text.strip_prefix('+').unwrap_or(text);
            normalized
                .parse::<i64>()
                .map_err(|error| format!("{context}: invalid integer '{text}': {error}"))
        }
        CValue::List(_) => Err(format!("{context}: expected integer, found list")),
    }
}

fn parse_i8(value: &CValue, context: &str) -> Result<i8, String> {
    let number = parse_i64(value, context)?;
    i8::try_from(number).map_err(|_| format!("{context}: integer {number} does not fit in i8"))
}

fn parse_i16(value: &CValue, context: &str) -> Result<i16, String> {
    let number = parse_i64(value, context)?;
    i16::try_from(number).map_err(|_| format!("{context}: integer {number} does not fit in i16"))
}
fn as_list<'a>(value: &'a CValue, context: &str) -> Result<&'a [CValue], String> {
    match value {
        CValue::List(items) => Ok(items),
        CValue::Number(_) => Err(format!("{context}: expected brace-enclosed list")),
    }
}

fn expect_len<T>(items: &[T], expected: usize, context: &str) -> Result<(), String> {
    if items.len() == expected {
        Ok(())
    } else {
        Err(format!(
            "{context}: expected {expected} elements, found {}",
            items.len()
        ))
    }
}

fn ymd_to_mjd(year: i64, month: i64, day: i64) -> Result<i64, String> {
    if !(1..=12).contains(&month) {
        return Err(format!("invalid month {month}"));
    }
    if !(1..=31).contains(&day) {
        return Err(format!("invalid day {day}"));
    }
    let a = (14 - month).div_euclid(12);
    let y = year + 4800 - a;
    let m = month + 12 * a - 3;
    let jdn = day + (153 * m + 2).div_euclid(5) + 365 * y + y.div_euclid(4) - y.div_euclid(100)
        + y.div_euclid(400)
        - 32045;
    Ok(jdn - 2_400_001)
}

/// Parses `dat.c`: `drift[14][2]` and `_changes[42]` into 42 leap entries.
pub fn parse_dat(source: &str) -> Result<Vec<LeapEntry>, String> {
    let context = "dat.c";
    let tokens = tokenize(source).map_err(|error| format!("{context}: {error}"))?;

    let drift_value = find_initializer(&tokens, "drift", context)?;
    let drift_rows = as_list(&drift_value, "dat.c drift")?;
    expect_len(drift_rows, IERS_DRIFT_COUNT, "dat.c drift")?;
    let mut drift = Vec::with_capacity(IERS_DRIFT_COUNT);
    for (index, row) in drift_rows.iter().enumerate() {
        let row_context = format!("dat.c drift[{index}]");
        let fields = as_list(row, &row_context)?;
        expect_len(fields, 2, &row_context)?;
        let reference_mjd = parse_f64(&fields[0], &format!("{row_context} ref MJD"))?;
        if reference_mjd.fract() != 0.0 {
            return Err(format!(
                "{row_context}: reference MJD {reference_mjd} is not an integer"
            ));
        }
        let rate_per_day = parse_f64(&fields[1], &format!("{row_context} rate"))?;
        drift.push((reference_mjd as i64, rate_per_day));
    }

    let changes_value = find_initializer(&tokens, "_changes", context)?;
    let changes_rows = as_list(&changes_value, "dat.c _changes")?;
    expect_len(changes_rows, IERS_LEAP_ENTRY_COUNT, "dat.c _changes")?;
    let mut entries = Vec::with_capacity(IERS_LEAP_ENTRY_COUNT);
    let mut previous_mjd: Option<i64> = None;
    for (index, row) in changes_rows.iter().enumerate() {
        let row_context = format!("dat.c _changes[{index}]");
        let fields = as_list(row, &row_context)?;
        expect_len(fields, 3, &row_context)?;
        let year = parse_i64(&fields[0], &format!("{row_context} year"))?;
        let month = parse_i64(&fields[1], &format!("{row_context} month"))?;
        let delat = parse_f64(&fields[2], &format!("{row_context} delat"))?;
        let mjd = ymd_to_mjd(year, month, 1).map_err(|error| format!("{row_context}: {error}"))?;
        if let Some(previous) = previous_mjd {
            if mjd <= previous {
                return Err(format!(
                    "{row_context}: effective MJD {mjd} is not after {previous}"
                ));
            }
        }
        previous_mjd = Some(mjd);
        let (ref_mjd, rate_per_day) = if index < IERS_DRIFT_COUNT {
            drift[index]
        } else {
            (mjd, 0.0)
        };
        entries.push(LeapEntry {
            mjd,
            ref_mjd,
            offset_at_ref: delat,
            rate_per_day,
        });
    }
    Ok(entries)
}

/// Parses `dtdb.c`: `fairhd[787][3]`.
pub fn parse_dtdb(source: &str) -> Result<Vec<DtdbTerm>, String> {
    let context = "dtdb.c";
    let tokens = tokenize(source).map_err(|error| format!("{context}: {error}"))?;
    let value = find_initializer(&tokens, "fairhd", context)?;
    let rows = as_list(&value, "dtdb.c fairhd")?;
    expect_len(rows, DTDB_TERM_COUNT, "dtdb.c fairhd")?;
    let mut terms = Vec::with_capacity(DTDB_TERM_COUNT);
    for (index, row) in rows.iter().enumerate() {
        let row_context = format!("dtdb.c fairhd[{index}]");
        let fields = as_list(row, &row_context)?;
        expect_len(fields, 3, &row_context)?;
        terms.push(DtdbTerm {
            amp_s: parse_f64(&fields[0], &format!("{row_context} amplitude"))?,
            freq_rad_per_millennium: parse_f64(&fields[1], &format!("{row_context} frequency"))?,
            phase_rad: parse_f64(&fields[2], &format!("{row_context} phase"))?,
        });
    }
    Ok(terms)
}

/// Parses `nut00b.c`: `x[77]` plus the fixed `DPPLAN`/`DEPLAN` offsets.
pub fn parse_nut00b(source: &str) -> Result<Nut00bTables, String> {
    let context = "nut00b.c";
    let tokens = tokenize(source).map_err(|error| format!("{context}: {error}"))?;
    let value = find_initializer(&tokens, "x", context)?;
    let rows = as_list(&value, "nut00b.c x")?;
    expect_len(rows, NUT00B_TERM_COUNT, "nut00b.c x")?;
    let mut terms = Vec::with_capacity(NUT00B_TERM_COUNT);
    for (index, row) in rows.iter().enumerate() {
        let row_context = format!("nut00b.c x[{index}]");
        let fields = as_list(row, &row_context)?;
        expect_len(fields, 11, &row_context)?;
        terms.push(Nut00bTerm {
            nl: parse_i8(&fields[0], &format!("{row_context} nl"))?,
            nlp: parse_i8(&fields[1], &format!("{row_context} nlp"))?,
            nf: parse_i8(&fields[2], &format!("{row_context} nf"))?,
            nd: parse_i8(&fields[3], &format!("{row_context} nd"))?,
            nom: parse_i8(&fields[4], &format!("{row_context} nom"))?,
            ps: parse_f64(&fields[5], &format!("{row_context} ps"))?,
            pst: parse_f64(&fields[6], &format!("{row_context} pst"))?,
            pc: parse_f64(&fields[7], &format!("{row_context} pc"))?,
            ec: parse_f64(&fields[8], &format!("{row_context} ec"))?,
            ect: parse_f64(&fields[9], &format!("{row_context} ect"))?,
            es: parse_f64(&fields[10], &format!("{row_context} es"))?,
        });
    }
    let dpplan = parse_dmas2r_offset(&tokens, "DPPLAN", context)?;
    let deplan = parse_dmas2r_offset(&tokens, "DEPLAN", context)?;
    Ok(Nut00bTables {
        terms,
        dpplan,
        deplan,
    })
}

/// Parses `nut00a.c`: `xls[678]` luni-solar and `xpl[687]` planetary terms.
pub fn parse_nut00a(source: &str) -> Result<Nut00aTables, String> {
    let context = "nut00a.c";
    let tokens = tokenize(source).map_err(|error| format!("{context}: {error}"))?;

    let xls_value = find_initializer(&tokens, "xls", context)?;
    let xls_rows = as_list(&xls_value, "nut00a.c xls")?;
    expect_len(xls_rows, NUT00A_LUNISOLAR_COUNT, "nut00a.c xls")?;
    let mut lunisolar = Vec::with_capacity(NUT00A_LUNISOLAR_COUNT);
    for (index, row) in xls_rows.iter().enumerate() {
        let row_context = format!("nut00a.c xls[{index}]");
        let fields = as_list(row, &row_context)?;
        expect_len(fields, 11, &row_context)?;
        lunisolar.push(Nut00aTerm {
            nl: parse_i8(&fields[0], &format!("{row_context} nl"))?,
            nlp: parse_i8(&fields[1], &format!("{row_context} nlp"))?,
            nf: parse_i8(&fields[2], &format!("{row_context} nf"))?,
            nd: parse_i8(&fields[3], &format!("{row_context} nd"))?,
            nom: parse_i8(&fields[4], &format!("{row_context} nom"))?,
            sp: parse_f64(&fields[5], &format!("{row_context} sp"))?,
            spt: parse_f64(&fields[6], &format!("{row_context} spt"))?,
            cp: parse_f64(&fields[7], &format!("{row_context} cp"))?,
            ce: parse_f64(&fields[8], &format!("{row_context} ce"))?,
            cet: parse_f64(&fields[9], &format!("{row_context} cet"))?,
            se: parse_f64(&fields[10], &format!("{row_context} se"))?,
        });
    }

    let xpl_value = find_initializer(&tokens, "xpl", context)?;
    let xpl_rows = as_list(&xpl_value, "nut00a.c xpl")?;
    expect_len(xpl_rows, NUT00A_PLANETARY_COUNT, "nut00a.c xpl")?;
    let mut planetary = Vec::with_capacity(NUT00A_PLANETARY_COUNT);
    for (index, row) in xpl_rows.iter().enumerate() {
        let row_context = format!("nut00a.c xpl[{index}]");
        let fields = as_list(row, &row_context)?;
        expect_len(fields, 17, &row_context)?;
        planetary.push(Nut00aPlanetTerm {
            nl: parse_i8(&fields[0], &format!("{row_context} nl"))?,
            nf: parse_i8(&fields[1], &format!("{row_context} nf"))?,
            nd: parse_i8(&fields[2], &format!("{row_context} nd"))?,
            nom: parse_i8(&fields[3], &format!("{row_context} nom"))?,
            nme: parse_i8(&fields[4], &format!("{row_context} nme"))?,
            nve: parse_i8(&fields[5], &format!("{row_context} nve"))?,
            nea: parse_i8(&fields[6], &format!("{row_context} nea"))?,
            nma: parse_i8(&fields[7], &format!("{row_context} nma"))?,
            nju: parse_i8(&fields[8], &format!("{row_context} nju"))?,
            nsa: parse_i8(&fields[9], &format!("{row_context} nsa"))?,
            nur: parse_i8(&fields[10], &format!("{row_context} nur"))?,
            nne: parse_i8(&fields[11], &format!("{row_context} nne"))?,
            npa: parse_i8(&fields[12], &format!("{row_context} npa"))?,
            sp: parse_i16(&fields[13], &format!("{row_context} sp"))?,
            cp: parse_i16(&fields[14], &format!("{row_context} cp"))?,
            se: parse_i16(&fields[15], &format!("{row_context} se"))?,
            ce: parse_i16(&fields[16], &format!("{row_context} ce"))?,
        });
    }

    Ok(Nut00aTables {
        lunisolar,
        planetary,
    })
}

fn parse_s06_group(
    tokens: &[Token],
    name: &str,
    expected: usize,
    context: &str,
) -> Result<Vec<S06Term>, String> {
    let value = find_initializer(tokens, name, context)?;
    let group_context = format!("s06.c {name}");
    let rows = as_list(&value, &group_context)?;
    expect_len(rows, expected, &group_context)?;
    let mut terms = Vec::with_capacity(expected);
    for (index, row) in rows.iter().enumerate() {
        let row_context = format!("{group_context}[{index}]");
        let fields = as_list(row, &row_context)?;
        expect_len(fields, 3, &row_context)?;
        let coefficients = as_list(&fields[0], &format!("{row_context} nfa"))?;
        expect_len(coefficients, 8, &format!("{row_context} nfa"))?;
        let mut nfa = [0_i8; 8];
        for (slot, coefficient) in nfa.iter_mut().zip(coefficients) {
            *slot = parse_i8(coefficient, &format!("{row_context} nfa"))?;
        }
        terms.push(S06Term {
            nfa,
            s: parse_f64(&fields[1], &format!("{row_context} s"))?,
            c: parse_f64(&fields[2], &format!("{row_context} c"))?,
        });
    }
    Ok(terms)
}

/// Parses `s06.c`: `sp[6]` and `s0[33]`, `s1[3]`, `s2[25]`, `s3[4]`, `s4[1]`.
pub fn parse_s06(source: &str) -> Result<S06Tables, String> {
    let context = "s06.c";
    let tokens = tokenize(source).map_err(|error| format!("{context}: {error}"))?;
    let sp_value = find_initializer(&tokens, "sp", context)?;
    let sp_items = as_list(&sp_value, "s06.c sp")?;
    expect_len(sp_items, S06_SP_COUNT, "s06.c sp")?;
    let mut sp = [0.0_f64; S06_SP_COUNT];
    for (index, item) in sp_items.iter().enumerate() {
        sp[index] = parse_f64(item, &format!("s06.c sp[{index}]"))?;
    }
    Ok(S06Tables {
        sp,
        s0: parse_s06_group(&tokens, "s0", S06_GROUP_COUNTS[0], context)?,
        s1: parse_s06_group(&tokens, "s1", S06_GROUP_COUNTS[1], context)?,
        s2: parse_s06_group(&tokens, "s2", S06_GROUP_COUNTS[2], context)?,
        s3: parse_s06_group(&tokens, "s3", S06_GROUP_COUNTS[3], context)?,
        s4: parse_s06_group(&tokens, "s4", S06_GROUP_COUNTS[4], context)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::Path;

    fn erfa_path(name: &str) -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../data/erfa")
            .join(name)
    }

    #[test]
    fn parses_comments_nested_lists_signs_and_suffixes() {
        let source = r#"
            /* leading comment */
            static const double a[] = {
                { -1.5e-3f, +2.0, .5 }, // line comment
                { /* inner */ 1, -2 },
            };
        "#;
        let tokens = tokenize(source).unwrap();
        let value = find_initializer(&tokens, "a", "test").unwrap();
        let rows = as_list(&value, "a").unwrap();
        assert_eq!(rows.len(), 2);
        let first = as_list(&rows[0], "a[0]").unwrap();
        assert_eq!(parse_f64(&first[0], "first").unwrap(), -0.0015);
        assert_eq!(parse_f64(&first[1], "second").unwrap(), 2.0);
        assert_eq!(parse_f64(&first[2], "third").unwrap(), 0.5);
        let second = as_list(&rows[1], "a[1]").unwrap();
        assert_eq!(parse_i64(&second[0], "fourth").unwrap(), 1);
        assert_eq!(parse_i64(&second[1], "fifth").unwrap(), -2);
    }

    #[test]
    fn ymd_to_mjd_known_dates() {
        assert_eq!(ymd_to_mjd(1960, 1, 1).unwrap(), 36934);
        assert_eq!(ymd_to_mjd(1972, 1, 1).unwrap(), 41317);
        assert_eq!(ymd_to_mjd(2017, 1, 1).unwrap(), 57754);
    }

    #[test]
    fn parses_vendored_erfa_tables() {
        let dat = fs::read_to_string(erfa_path("dat.c")).unwrap();
        let entries = parse_dat(&dat).unwrap();
        assert_eq!(entries.len(), IERS_LEAP_ENTRY_COUNT);
        assert_eq!(
            entries[0],
            LeapEntry {
                mjd: 36934,
                ref_mjd: 37300,
                offset_at_ref: 1.417818,
                rate_per_day: 0.001296,
            }
        );
        assert_eq!(entries[14].mjd, 41317);
        assert_eq!(entries[14].ref_mjd, 41317);
        assert_eq!(entries[14].offset_at_ref, 10.0);
        assert_eq!(entries[14].rate_per_day, 0.0);
        assert_eq!(entries[41].mjd, 57754);
        assert_eq!(entries[41].offset_at_ref, 37.0);

        let dtdb = fs::read_to_string(erfa_path("dtdb.c")).unwrap();
        let terms = parse_dtdb(&dtdb).unwrap();
        assert_eq!(terms.len(), DTDB_TERM_COUNT);
        assert_eq!(
            terms[0],
            DtdbTerm {
                amp_s: 1656.674564e-6,
                freq_rad_per_millennium: 6283.075849991,
                phase_rad: 6.240054195,
            }
        );

        let nut00b = fs::read_to_string(erfa_path("nut00b.c")).unwrap();
        let nut = parse_nut00b(&nut00b).unwrap();
        assert_eq!(nut.terms.len(), NUT00B_TERM_COUNT);
        assert_eq!(
            nut.terms[0],
            Nut00bTerm {
                nl: 0,
                nlp: 0,
                nf: 0,
                nd: 0,
                nom: 1,
                ps: -172064161.0,
                pst: -174666.0,
                pc: 33386.0,
                ec: 92052331.0,
                ect: 9086.0,
                es: 15377.0,
            }
        );
        assert_eq!(nut.dpplan, -0.135 * (ERFA_DAS2R / 1e3));
        assert_eq!(nut.deplan, 0.388 * (ERFA_DAS2R / 1e3));

        let nut00a = fs::read_to_string(erfa_path("nut00a.c")).unwrap();
        let nut_a = parse_nut00a(&nut00a).unwrap();
        assert_eq!(nut_a.lunisolar.len(), NUT00A_LUNISOLAR_COUNT);
        assert_eq!(nut_a.planetary.len(), NUT00A_PLANETARY_COUNT);
        assert_eq!(
            nut_a.lunisolar[0],
            Nut00aTerm {
                nl: 0,
                nlp: 0,
                nf: 0,
                nd: 0,
                nom: 1,
                sp: -172_064_161.0,
                spt: -174_666.0,
                cp: 33_386.0,
                ce: 92_052_331.0,
                cet: 9_086.0,
                se: 15_377.0,
            }
        );
        assert_eq!(
            nut_a.lunisolar[677],
            Nut00aTerm {
                nl: 2,
                nlp: 0,
                nf: 2,
                nd: 4,
                nom: 1,
                sp: -3.0,
                spt: 0.0,
                cp: 0.0,
                ce: 2.0,
                cet: 0.0,
                se: 0.0,
            }
        );
        assert_eq!(
            nut_a.planetary[0],
            Nut00aPlanetTerm {
                nl: 0,
                nf: 0,
                nd: 0,
                nom: 0,
                nme: 0,
                nve: 0,
                nea: 8,
                nma: -16,
                nju: 4,
                nsa: 5,
                nur: 0,
                nne: 0,
                npa: 0,
                sp: 1440,
                cp: 0,
                se: 0,
                ce: 0,
            }
        );
        assert_eq!(nut_a.planetary[1].se, -42);
        assert_eq!(nut_a.planetary[1].ce, -40);
        assert_eq!(
            nut_a.planetary[686],
            Nut00aPlanetTerm {
                nl: 0,
                nf: 2,
                nd: 2,
                nom: 2,
                nme: 0,
                nve: 0,
                nea: 2,
                nma: 0,
                nju: -2,
                nsa: 0,
                nur: 0,
                nne: 0,
                npa: 0,
                sp: 3,
                cp: 0,
                se: 0,
                ce: -1,
            }
        );

        let s06 = fs::read_to_string(erfa_path("s06.c")).unwrap();
        let s = parse_s06(&s06).unwrap();
        assert_eq!(s.s0.len(), S06_GROUP_COUNTS[0]);
        assert_eq!(s.s1.len(), S06_GROUP_COUNTS[1]);
        assert_eq!(s.s2.len(), S06_GROUP_COUNTS[2]);
        assert_eq!(s.s3.len(), S06_GROUP_COUNTS[3]);
        assert_eq!(s.s4.len(), S06_GROUP_COUNTS[4]);
        assert_eq!(s.sp[0], 94.0e-6);
        assert_eq!(
            s.s0[0],
            S06Term {
                nfa: [0, 0, 0, 0, 1, 0, 0, 0],
                s: -2640.73e-6,
                c: 0.39e-6,
            }
        );
    }
}
