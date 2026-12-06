use super::*;

impl<'a, 'c> Cold<'_, 'a, 'c> {
    pub(super) fn tabular_environment(&mut self, name: &str, blocks: &mut Vec<Block>) -> R<()> {
        if name != "tabular" && name != "longtable" {
            self.argument_tokens();
        }
        if name == "tabular*" {
            self.skip_spaces();
            if !self.peek_raw().is_some_and(|tok| tok.kind() == Kind::Open) {
                return Err(Stop::Unexpected(
                    "Expected table column specification".into(),
                ));
            }
        }
        match self.tabular(name) {
            Ok(table) => blocks.push(table),
            Err(Stop::NestedDocument) => {
                let (_, closed) = self.environment_body_tokens(name);
                if !closed {
                    self.unclosed(name)?;
                }
                return Ok(());
            }
            Err(other) => return Err(other),
        }
        self.close_environment(name)
    }

    pub(super) fn figure(&mut self, name: &str) -> R<Block> {
        let mut placement = self
            .bracket_tokens()
            .map(|tokens| self.tokens_text(&tokens));
        if name == "subfigure" {
            self.argument_tokens();
            placement = None;
        }
        self.floats.push(Float::default());
        let content = self.blocks(End::Environment(name));
        let float = self.floats.pop().unwrap_or_default();
        let content = content?;
        let label = float.label.unwrap_or_default();
        self.number_float(0, &label);
        let mut attr = Attr {
            id: label,
            ..Attr::default()
        };
        if let Some(placement) = placement {
            attr.attributes.push(("latex-placement".into(), placement));
        }
        let caption = match float.caption {
            Some((short, long)) => Caption {
                short,
                long: vec![Block::Plain(long)],
            },
            None => Caption::default(),
        };
        let mut content = content;
        walk_blocks_mut(&mut content, |block| {
            if let Block::Para(inlines) = block
                && let [Inline::Image(b)] = inlines.as_slice()
                && matches!(b.1.as_slice(), [Inline::Str(text)] if text == "image")
            {
                *block = Block::Plain(vec![Inline::image(b.0.clone(), Vec::new(), b.2.clone())]);
            }
        });
        Ok(Block::figure(attr, caption, content))
    }

    pub(super) fn table_float(&mut self, name: &str) -> R<Vec<Block>> {
        self.skip_options()?;
        self.floats.push(Float::default());
        let content = self.blocks(End::Environment(name));
        let float = self.floats.pop().unwrap_or_default();
        let mut content = content?;
        if let Some(label) = &float.label {
            self.number_float(1, label);
        }
        for block in &mut content {
            if let Block::Table(table) = block {
                if let Some((short, long)) = float.caption.clone() {
                    table.caption = Caption {
                        short,
                        long: vec![Block::Plain(long)],
                    };
                }
                if let Some(label) = &float.label {
                    table.attr.id = label.clone();
                }
            }
        }
        Ok(content)
    }

    fn number_float(&mut self, kind: usize, label: &str) {
        if !label.is_empty() {
            self.float_counts[kind] += 1;
            let count = self.float_counts[kind];
            let sec0 = self.sections[0];
            self.section_numbers
                .insert(label.into(), theorem::numbered(sec0, count));
        }
    }

    /// A tabular environment, read in place up to its `\end`. As in Pandoc,
    /// the rows end at `\\` and the cells at `&` also inside a group, but
    /// not inside a nested environment, and each cell is read alone.
    fn tabular(&mut self, name: &str) -> R<Block> {
        self.skip_options()?;
        let spec = self.argument_tokens().unwrap_or_default();
        let cell_limit = self.context.limits.max_table_cells;
        let specifications = column_specifications(
            &spec,
            cell_limit,
            self.max_depth.min(64),
            self.input,
            &self.pool,
        )?;
        let columns = specifications.len();
        let mut rows = Vec::new();
        let mut head_rows = None;
        let mut rounds = Rounds::default();
        loop {
            self.round(&mut rounds)?;
            self.skip_blank();
            let plain_empty = self
                .peek_raw()
                .is_some_and(|tok| tok.kind() == Kind::Symbol('\\'));
            let rule = self.skip_rules()?;
            if rule && !rows.is_empty() && head_rows.is_none() {
                head_rows = Some(rows.len());
            }
            if self.peek_raw().is_none() || self.at_end_of(name) {
                break;
            }
            let available = cell_limit.saturating_sub(rows.len().saturating_mul(columns));
            if available < columns.max(1) {
                return Err(Stop::TableLimit);
            }
            let row = self.row_tokens(name, available)?;
            let empty_candidate = row.len() == 1
                && (plain_empty && row[0].is_empty()
                    || row[0]
                        .iter()
                        .find(|tok| {
                            !matches!(
                                tok.kind(),
                                Kind::Space | Kind::Newline | Kind::Par | Kind::Comment
                            )
                        })
                        .is_some_and(|tok| self.is_word(tok, "caption")));
            let mut cells = Vec::new();
            for (index, tokens) in row.into_iter().enumerate() {
                if specifications.get(index).is_some_and(|(_, math)| *math) {
                    let expanded = self.expand_tokens(tokens)?;
                    let text = self.tokens_text(&expanded);
                    cells.push(Cell {
                        content: vec![Block::Para(vec![Inline::Math(
                            MathType::InlineMath,
                            text.trim().into(),
                        )])],
                        ..Cell::default()
                    });
                } else {
                    cells.push(self.cell(tokens)?);
                }
            }
            if !rule && rows.is_empty() && empty_candidate && cells[0].content.is_empty() {
                continue;
            }
            rows.push(cells);
        }
        if rows.iter().any(|cells| cells.len() > columns) {
            return Err(Stop::Unexpected(Text::from(
                "a row has more cells than the table has columns",
            )));
        }
        let simple = rows
            .iter()
            .flatten()
            .all(|cell| matches!(cell.content.as_slice(), [] | [Block::Para(_)]));
        let mut rows: Vec<Row> = rows
            .into_iter()
            .map(|cells| Row {
                attr: Attr::default(),
                cells: fit_row(cells, columns, simple),
            })
            .collect();
        // Pandoc makes a head only of one row before the first rule.
        let head = match head_rows {
            Some(1) => rows.drain(..1).collect(),
            _ => Vec::new(),
        };
        Ok(Block::Table(Box::new(Table {
            col_specs: specifications.into_iter().map(|(spec, _)| spec).collect(),
            head: TableHead {
                attr: Attr::default(),
                rows: head,
            },
            bodies: vec![TableBody {
                body: rows,
                ..TableBody::default()
            }],
            ..Table::default()
        })))
    }

    /// True when the next tokens are `\end{NAME}`.
    fn at_end_of(&self, name: &str) -> bool {
        self.peek_raw().is_some_and(|tok| self.is_word(tok, "end"))
            && self.environment_name_ahead().as_deref() == Some(name)
    }

    /// The tokens of the cells of one row, up to its `\\` (which it
    /// consumes with a star and an option) or the `\end` of the table.
    /// An environment that has its `\end` is one unit of a cell.
    fn row_tokens(&mut self, name: &str, cell_limit: usize) -> R<Vec<Vec<Tok>>> {
        let mut cells = vec![Vec::new()];
        let mut open: Vec<Text> = Vec::new();
        while let Some(&tok) = self.peek_raw() {
            match tok.kind() {
                Kind::Word => match self.tok_word(&tok) {
                    Some("begin") if self.begin_is_closed() => {
                        open.push(self.environment_name_ahead().unwrap_or_default());
                    }
                    Some("end") => {
                        let ahead = self.environment_name_ahead();
                        if open.is_empty() && ahead.as_deref() == Some(name) {
                            break;
                        }
                        if open.last() == ahead.as_ref() {
                            open.pop();
                        }
                    }
                    Some("parbox") if open.is_empty() => {
                        if let Some(cell) = cells.last_mut() {
                            self.unknown_command_tokens(cell);
                        }
                        continue;
                    }
                    _ => {}
                },
                Kind::Tab if open.is_empty() => {
                    if cells.len() == cell_limit {
                        return Err(Stop::TableLimit);
                    }
                    self.bump();
                    cells.push(Vec::new());
                    continue;
                }
                Kind::Symbol('\\') if open.is_empty() => {
                    self.bump();
                    let starred = self.star();
                    self.bracket_tokens();
                    if !starred
                        && cells.len() == 1
                        && cells[0].is_empty()
                        && self.peek_raw().is_some_and(|tok| tok.kind() == Kind::Open)
                    {
                        continue;
                    }
                    break;
                }
                _ => {}
            }
            if let (Some(tok), Some(cell)) = (self.bump(), cells.last_mut()) {
                cell.push(tok);
            }
        }
        Ok(cells)
    }

    /// True when the next `\begin` has its `\end` in the input. A token of a
    /// macro expansion counts as closed.
    fn begin_is_closed(&self) -> bool {
        if !self.pending.is_empty() {
            return true;
        }
        let closed = self
            .closed_begins
            .get_or_init(|| match_environments(&self.tokens, self.input, &self.pool));
        closed.contains(&self.raw_position())
    }

    /// One cell. A parse error inside ends the cell: the cell keeps the
    /// blocks before the error, as in Pandoc.
    pub(super) fn cell(&mut self, tokens: Vec<Tok>) -> R<Cell> {
        self.scope(|parser| {
            parser.with_tokens(tokens, |parser| {
                let saved = (parser.cell_copies, parser.top_depth);
                (parser.cell_copies, parser.top_depth) = (parser.copies, parser.depth);
                let cell = parser.cell_content();
                (parser.cell_copies, parser.top_depth) = saved;
                cell
            })
        })
    }

    fn cell_content(&mut self) -> R<Cell> {
        let mut cell = Cell::default();
        self.skip_spaces();
        let first = self.peek_kind()?;
        if first == Some(Kind::Word) {
            let word = self
                .peek_raw()
                .and_then(|tok| self.tok_word_cow(tok))
                .unwrap_or_default();
            if word == "label" && !self.raw_tex() {
                self.check_argument("label", 1)?;
                self.bump();
                self.star();
                let label = self.argument_text()?;
                if let Some(float) = self.floats.last_mut() {
                    float.label = Some(label);
                }
            } else if word == "multirow" {
                self.bump();
                self.skip_options()?;
                self.argument_tokens();
                self.argument_tokens();
                self.skip_options()?;
                let content = self.argument_tokens().unwrap_or_default();
                self.unread(content);
            } else if word == "tabularnewline" {
                self.bump();
            } else if word == "multicolumn" {
                self.bump();
                let span = self.argument_text()?;
                let spec = self.argument_tokens().unwrap_or_default();
                cell.col_span = span.trim().parse().unwrap_or(1);
                cell.align = column_specifications(
                    &spec,
                    self.context.limits.max_table_cells,
                    self.max_depth.min(64),
                    self.input,
                    &self.pool,
                )?
                .first()
                .map_or(Alignment::AlignDefault, |(spec, _)| spec.align);
                let content = self.argument_tokens().unwrap_or_default();
                self.unread(content);
            }
        }
        match self.blocks_into(&mut cell.content, End::Input) {
            Ok(()) | Err(Stop::Unexpected(_)) => Ok(cell),
            Err(other) => Err(other),
        }
    }

    /// Skips the spaces and the rules between rows. Returns true when a
    /// rule was there.
    fn skip_rules(&mut self) -> R<bool> {
        let mut rule = false;
        let mut rounds = Rounds::default();
        loop {
            self.round(&mut rounds)?;
            self.skip_blank();
            if self.peek_kind()? != Some(Kind::Word) {
                return Ok(rule);
            }
            let Some(word) = self.peek_raw().and_then(|tok| self.tok_word(tok)) else {
                return Ok(rule);
            };
            match word {
                "hline" | "toprule" | "midrule" | "bottomrule" => {
                    self.bump();
                    rule = true;
                }
                "cline" | "cmidrule" => {
                    self.bump();
                    return Ok(true);
                }
                _ => return Ok(rule),
            }
        }
    }
}

/// The cells of a row with the column count of the table: Pandoc drops
/// the cells after the last column and adds empty cells to a short row.
/// In a table where each cell holds one paragraph at most, the paragraphs
/// are plain.
fn fit_row(cells: Vec<Cell>, columns: usize, simple: bool) -> Vec<Cell> {
    let mut used = 0usize;
    let mut fitted = Vec::with_capacity(columns);
    for mut cell in cells {
        if used >= columns {
            break;
        }
        let span = usize::try_from(cell.col_span.max(1))
            .unwrap_or(1)
            .min(columns - used);
        cell.col_span = i64::try_from(span).unwrap_or(1);
        used += span;
        if simple && let [Block::Para(inlines)] = cell.content.as_mut_slice() {
            cell.content = vec![Block::Plain(std::mem::take(inlines))];
        }
        fitted.push(cell);
    }
    fitted.resize_with(fitted.len() + columns.saturating_sub(used), Cell::default);
    fitted
}

fn column_specifications(
    spec: &[Tok],
    limit: usize,
    depth: usize,
    input: &str,
    pool: &TextPool,
) -> R<Vec<(ColSpec, bool)>> {
    if depth == 0 {
        return Err(Stop::TooDeep);
    }
    let mut columns = Vec::new();
    let mut iter = spec.iter();
    let mut math_prefix = false;
    let mut math_suffix = false;
    while let Some(tok) = iter.next() {
        match tok.kind() {
            Kind::Letters => {
                for letter in tok.text(input, pool).chars() {
                    let align = match letter {
                        'l' | 'X' | 'p' | 'm' | 'b' => Alignment::AlignLeft,
                        'c' => Alignment::AlignCenter,
                        'r' => Alignment::AlignRight,
                        _ => continue,
                    };
                    let width = if matches!(letter, 'p' | 'm' | 'b') {
                        let mut text = Text::default();
                        read_token_group(&mut iter, |tok| text.push_str(tok.text(input, pool)));
                        relative_column_width(&text)
                    } else {
                        ColWidth::ColWidthDefault
                    };
                    if columns.len() == limit {
                        return Err(Stop::TableLimit);
                    }
                    columns.push((ColSpec { align, width }, std::mem::take(&mut math_prefix)));
                    math_suffix = false;
                }
            }
            Kind::Other('*') => {
                let mut count = Text::default();
                read_token_group(&mut iter, |tok| count.push_str(tok.text(input, pool)));
                let mut repeating = Vec::new();
                read_token_group(&mut iter, |tok| repeating.push(*tok));
                let Some(count) = count
                    .trim()
                    .parse::<usize>()
                    .ok()
                    .filter(|count| *count > 0)
                else {
                    continue;
                };
                let available = limit - columns.len();
                let repeating =
                    column_specifications(&repeating, available / count, depth - 1, input, pool)?;
                if !repeating.is_empty() {
                    columns.reserve(repeating.len() * count);
                    for _ in 0..count {
                        columns.extend_from_slice(&repeating);
                    }
                }
            }
            Kind::Other('>' | '<') => {
                let mut text = Text::default();
                read_token_group(&mut iter, |tok| text.push_str(tok.text(input, pool)));
                let math = text.trim() == "$";
                if tok.kind() == Kind::Other('>') {
                    math_prefix = math;
                } else if let Some((_, previous)) = columns.last_mut() {
                    math_suffix |= math;
                    *previous &= math_suffix;
                }
            }
            Kind::Other('@' | '!') => read_token_group(&mut iter, |_| {}),
            _ => {}
        }
    }
    Ok(columns)
}

pub(super) fn read_token_group<'a>(
    iter: &mut impl Iterator<Item = &'a Tok>,
    mut read: impl FnMut(&Tok),
) {
    let mut nesting = 0usize;
    for tok in iter {
        match tok.kind() {
            Kind::Open => nesting += 1,
            Kind::Close => {
                nesting = nesting.saturating_sub(1);
                if nesting == 0 {
                    return;
                }
            }
            _ if nesting == 0 => return,
            _ => {}
        }
        if nesting != 1 || tok.kind() != Kind::Open {
            read(tok);
        }
    }
}

fn relative_column_width(text: &str) -> ColWidth {
    text.strip_suffix(r"\linewidth")
        .map(str::trim)
        .filter(|width| width.starts_with(|ch: char| ch.is_ascii_digit()))
        .and_then(|width| width.parse::<f64>().ok())
        .filter(|width| width.is_finite() && *width >= 0.0)
        .map_or(ColWidth::ColWidthDefault, ColWidth::ColWidth)
}
