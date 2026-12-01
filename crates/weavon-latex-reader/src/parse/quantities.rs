use super::*;

impl<'c> Parser<'c> {
    pub(super) fn measurement(&mut self, name: &str, out: &mut Inlines) -> R<()> {
        let options = self
            .bracket_tokens()
            .map_or_else(Text::new, |tokens| tokens_text(&tokens));
        let per_symbol =
            key_value_options(&options).any(|(key, value)| key == "per-mode" && value == "symbol");
        if name == "ang" {
            let angle = self.argument_text()?;
            for (part, suffix) in angle.split(';').zip(["°", "′", "″"]) {
                let part = part.trim().trim_start_matches('+');
                if !part.is_empty() {
                    out.push_str(part);
                    out.push_str(suffix);
                }
            }
            return Ok(());
        }
        let mut values = Vec::new();
        let count = match name {
            "si" => 0,
            "SIrange" | "numrange" => 2,
            _ => 1,
        };
        let has_unit = !name.starts_with("num");
        let is_list = name.ends_with("list");
        for index in 0..count {
            if index > 0 {
                self.check_argument(name, 0)?;
            }
            let value = self.argument_text()?;
            let prefix = if has_unit
                && self
                    .peek_raw()
                    .is_some_and(|tok| tok.kind == Kind::Other('['))
            {
                self.bracket_inlines()?.unwrap_or_default()
            } else {
                Vec::new()
            };
            if is_list {
                values.extend(value.split(';').map(|item| (item.to_owned(), Vec::new())));
            } else {
                values.push((value, prefix));
            }
        }
        let mut unit = Inlines::default();
        if has_unit {
            if let Some(tokens) = self.argument_tokens() {
                append_measurement_unit(&mut unit, &self.expand_tokens(tokens)?, per_symbol);
            } else {
                self.ends_inside("unexpected ()")?;
            }
        }
        if name == "si" {
            out.append(unit);
            return Ok(());
        }
        let count = values.len();
        for (index, (value, prefix)) in values.into_iter().enumerate() {
            if index > 0 && is_list {
                if count > 2 || index + 1 != count {
                    out.push_str(",");
                }
                out.push(Inline::Space);
                if index + 1 == count {
                    out.push_str("&");
                    out.push(Inline::Space);
                }
            } else if index > 0 {
                out.push_str("–");
            }
            if !prefix.is_empty() {
                out.append(Inlines(prefix));
                out.push_str(NBSP);
            }
            append_measurement_number(out, value.trim());
            if !unit.0.is_empty() {
                out.push_str(NBSP);
                out.append(unit.clone());
            }
        }
        Ok(())
    }

    pub(super) fn tex_length(&mut self) -> R<()> {
        self.skip_spaces();
        if self
            .peek_raw()
            .is_some_and(|tok| matches!(tok.kind, Kind::Other('+' | '-')))
        {
            self.bump();
        }
        let digits = |tok: &Tok| {
            matches!(tok.kind, Kind::Letters(_)) && tok.text.bytes().all(|b| b.is_ascii_digit())
        };
        let integer = self.peek_raw().is_some_and(digits);
        if integer {
            self.bump();
        }
        let decimal = self
            .peek_raw()
            .is_some_and(|tok| tok.kind == Kind::Other('.'));
        if decimal {
            self.bump();
        }
        if (integer || decimal) && self.peek_raw().is_some_and(digits) {
            self.bump();
        }
        self.skip_word_spaces();
        let Some(tok) = self.peek_raw() else {
            return self.ends_inside("unexpected ()");
        };
        let unit = tok.text.trim_start_matches(|c: char| c.is_ascii_digit());
        if (!integer && unit == tok.text)
            || !matches!(
                unit,
                "pt" | "pc" | "in" | "bp" | "cm" | "mm" | "dd" | "cc" | "sp" | "em" | "ex" | "mu"
            )
        {
            return Err(self.unexpected_word());
        }
        self.bump();
        Ok(())
    }
}

fn append_measurement_number(out: &mut Inlines, value: &str) {
    let mut factors = value.split(" x ").peekable();
    while let Some(factor) = factors.next() {
        append_measurement_factor(out, factor);
        if factors.peek().is_some() {
            out.push_str("\u{a0}×\u{a0}");
        }
    }
}

fn append_measurement_factor(out: &mut Inlines, value: &str) {
    let number = value.trim().trim_start_matches('+').replace(',', ".");
    let value = number.as_str();
    if let Some((first, second)) = value.split_once("\\pm").or_else(|| value.split_once("+-")) {
        out.push_str(&first.trim().replace('-', "−"));
        out.push_str("\u{a0}±\u{a0}");
        out.push_str(&second.trim().replace('-', "−"));
        return;
    }
    if let Some((number, digits)) = value
        .strip_suffix(')')
        .and_then(|value| value.split_once('('))
        && let Ok(uncertainty) = digits.parse::<u64>()
        && number.parse::<f64>().is_ok()
    {
        let places = number
            .split_once('.')
            .map_or(0, |(_, fraction)| fraction.len());
        let digits = uncertainty.to_string();
        let offset = digits.len().saturating_sub(places);
        let mut uncertainty = digits[..offset].to_owned();
        if places > 0 && uncertainty != "0" {
            if uncertainty.is_empty() {
                uncertainty.push('0');
            }
            uncertainty.push('.');
            uncertainty.extend(std::iter::repeat_n(
                '0',
                places.saturating_sub(digits.len()),
            ));
            uncertainty.push_str(&digits[offset..]);
        }
        if places > 0 {
            uncertainty.truncate(
                uncertainty
                    .trim_end_matches('0')
                    .trim_end_matches('.')
                    .len(),
            );
        }
        out.push_str(&number.replace('-', "−"));
        out.push_str("\u{a0}±\u{a0}");
        out.push_str(if uncertainty.is_empty() {
            "0"
        } else {
            &uncertainty
        });
        return;
    }
    let normalized = value.replace('-', "−");
    if let Some((mantissa, exponent)) = value.split_once(['e', 'E'])
        && mantissa.parse::<f64>().is_ok()
        && let Ok(exponent) = exponent.parse::<i64>()
    {
        let normalized = mantissa.replace('-', "−");
        if let Some(fraction) = normalized.strip_prefix("−.") {
            out.push_str(&format!("−0.{fraction}"));
        } else {
            if normalized.starts_with('.') {
                out.push_str("0");
            }
            out.push_str(&normalized);
        }
        out.push_str("\u{a0}×\u{a0}10");
        out.push(Inline::Superscript(vec![Inline::Str(
            exponent.to_string().replace('-', "−"),
        )]));
    } else {
        out.push_str(&normalized);
    }
}

fn append_measurement_unit(out: &mut Inlines, tokens: &[Tok], per_symbol: bool) {
    if !tokens
        .iter()
        .any(|token| matches!(token.kind, Kind::Word(_)))
    {
        let mut tokens = tokens.iter().peekable();
        while let Some(token) = tokens.next() {
            match token.kind {
                Kind::Other('.') | Kind::Space | Kind::Tilde => out.push_str(NBSP),
                Kind::Sup | Kind::Sub => {
                    let value = unit_power(&mut tokens).replace('-', "−");
                    let text = vec![Inline::Str(value)];
                    out.push(if token.kind == Kind::Sup {
                        Inline::Superscript(text)
                    } else {
                        Inline::Subscript(text)
                    });
                }
                Kind::Comment => {}
                _ => out.push_str(&token.text),
            }
        }
        return;
    }
    let mut tokens = tokens
        .iter()
        .filter(|tok| tok.kind != Kind::Comment)
        .peekable();
    let mut first = true;
    while tokens.peek().is_some() {
        let next = |tokens: &mut std::iter::Peekable<_>, word| {
            tokens.next_if(|tok: &&Tok| tok.is_word(word)).is_some()
        };
        while tokens
            .next_if(|tok| matches!(tok.kind, Kind::Space | Kind::Newline | Kind::Par))
            .is_some()
        {}
        if tokens.peek().is_none() {
            break;
        }
        let per = next(&mut tokens, "per");
        let power = if next(&mut tokens, "square") {
            Some("2".into())
        } else if next(&mut tokens, "cubic") {
            Some("3".into())
        } else if next(&mut tokens, "raisetothe") {
            Some(unit_power(&mut tokens))
        } else {
            None
        };
        let mut unit = Text::new();
        while let Some(prefix) = tokens
            .next_if(|tok| unit_prefix(tok).is_some())
            .and_then(unit_prefix)
        {
            unit.push_str(prefix);
        }
        let Some(base) = tokens.next() else {
            break;
        };
        match &base.kind {
            Kind::Word(name) => unit.push_str(unit_symbol(name)),
            Kind::Symbol(symbol) => unit.push(*symbol),
            _ => {
                unit.push_str(&base.text);
                while let Some(tok) =
                    tokens.next_if(|tok| matches!(tok.kind, Kind::Letters(_) | Kind::Other(_)))
                {
                    unit.push_str(&tok.text);
                }
            }
        }
        let power = power.or_else(|| {
            if next(&mut tokens, "squared") {
                Some("2".into())
            } else if next(&mut tokens, "cubed") {
                Some("3".into())
            } else if next(&mut tokens, "tothe") {
                Some(unit_power(&mut tokens))
            } else {
                None
            }
        });
        if per && per_symbol {
            out.push_str("/");
        } else if !first || per {
            out.push_str(NBSP);
        }
        out.push_str(&unit);
        let inverse = per && !first && !per_symbol;
        if let Some(power) = power.or_else(|| inverse.then(|| "1".into())) {
            let power = power.replace('-', "−");
            let value = if inverse {
                format!("−{power}")
            } else {
                power
            };
            out.push(Inline::Superscript(vec![Inline::Str(value)]));
        }
        first = false;
    }
}

fn unit_power<'a>(tokens: &mut std::iter::Peekable<impl Iterator<Item = &'a Tok>>) -> Text {
    if tokens.next_if(|tok| tok.kind == Kind::Open).is_none() {
        return tokens.next().map_or_else(Text::new, |tok| tok.text.clone());
    }
    let mut depth = 1usize;
    let mut power = Text::new();
    for tok in tokens {
        match tok.kind {
            Kind::Open => depth += 1,
            Kind::Close => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            _ => {}
        }
        power.push_str(&tok.text);
    }
    power
}

fn unit_prefix(tok: &Tok) -> Option<&'static str> {
    let Kind::Word(name) = &tok.kind else {
        return None;
    };
    Some(match name.as_str() {
        "yocto" => "y",
        "zepto" => "z",
        "atto" => "a",
        "femto" => "f",
        "pico" => "p",
        "nano" => "n",
        "micro" => "μ",
        "milli" => "m",
        "centi" => "c",
        "deci" | "deca" | "deka" => "d",
        "hecto" => "h",
        "kilo" => "k",
        "mega" => "M",
        "giga" => "G",
        "tera" => "T",
        "peta" => "P",
        "exa" => "E",
        "zetta" => "Z",
        "yotta" => "Y",
        _ => return None,
    })
}

fn unit_symbol(name: &str) -> &'static str {
    match name {
        "metre" | "meter" | "m" => "m",
        "ms" => "ms",
        "gram" => "g",
        "kilogram" => "kg",
        "second" => "s",
        "minute" => "min",
        "hour" => "h",
        "day" => "d",
        "ampere" => "A",
        "kelvin" => "K",
        "mole" => "mol",
        "candela" => "cd",
        "radian" => "rad",
        "steradian" => "sr",
        "hertz" => "Hz",
        "newton" => "N",
        "pascal" => "Pa",
        "joule" => "J",
        "watt" => "W",
        "coulomb" => "C",
        "volt" => "V",
        "farad" => "F",
        "ohm" => "Ω",
        "siemens" => "S",
        "weber" => "Wb",
        "tesla" => "T",
        "henry" => "H",
        "lumen" => "lm",
        "lux" => "lx",
        "becquerel" => "Bq",
        "gray" => "Gy",
        "sievert" => "Sv",
        "katal" => "kat",
        "liter" => "L",
        "litre" => "l",
        "tonne" => "t",
        "degree" => "°",
        "arcminute" => "′",
        "arcsecond" => "″",
        "electronvolt" => "eV",
        "angstrom" => "Å",
        "percent" => "%",
        "bar" => "bar",
        "celsius" | "degreeCelsius" => "°C",
        _ => letter_symbol(name).unwrap_or_default(),
    }
}
