use super::*;

#[test]
fn beamer_table_caption_below() {
    let input = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Table", "c": [["", [], []], [null, [{"t": "Plain", "c": [{"t": "Str", "c": "cap"}]}]], [[{"t": "AlignDefault"}, {"t": "ColWidthDefault"}]], [["", [], []], []], [[["", [], []], 0, [], [[["", [], []], [[["", [], []], {"t": "AlignDefault"}, 1, 1, [{"t": "Plain", "c": [{"t": "Str", "c": "x"}]}]]]]]]], [["", [], []], []]]}]}"###;
    let expected = r###"\begin{frame}
\begin{longtable}[]{@{}l@{}}
\toprule\noalign{}
\endhead
x \\
\bottomrule\noalign{}
\tabularnewline
\caption{cap}
\end{longtable}
\end{frame}"###;
    assert_eq!(
        render(input, "beamer", |options| {
            let _ = &options;
            options.table_caption_position = CaptionPosition::CaptionBelow;
        }),
        expected
    );
}

#[test]
fn beamer_section_frame_options() {
    let input = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Header", "c": [1, ["", ["allowframebreaks"], []], [{"t": "Str", "c": "A"}]]}, {"t": "Para", "c": [{"t": "Str", "c": "x"}]}]}"###;
    let expected = r###"\section{A}

\begin{frame}[allowframebreaks]{A}
x
\end{frame}"###;
    assert_eq!(
        render(input, "beamer", |options| {
            let _ = &options;
            options.slide_level = Some(2);
        }),
        expected
    );
}

#[test]
fn beamer_section_frame_fragile() {
    let input = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Header", "c": [1, ["", ["shrink"], []], [{"t": "Str", "c": "A"}]]}, {"t": "Para", "c": [{"t": "Code", "c": [["", [], []], "c"]}]}]}"###;
    let expected = r###"\section{A}

\begin{frame}[fragile,shrink]{A}
\texttt{c}
\end{frame}"###;
    assert_eq!(
        render(input, "beamer", |options| {
            let _ = &options;
            options.slide_level = Some(3);
        }),
        expected
    );
}

#[test]
fn beamer_fragile_attribute() {
    let input = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Header", "c": [1, ["", [], [["fragile", "singleslide"]]], [{"t": "Str", "c": "A"}]]}, {"t": "Para", "c": [{"t": "Str", "c": "x"}]}]}"###;
    let expected = r###"\begin{frame}[fragile=singleslide]{A}
x
\end{frame}"###;
    assert_eq!(
        render(input, "beamer", |options| {
            let _ = &options;
        }),
        expected
    );
}

#[test]
fn beamer_column_align() {
    let input = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Header", "c": [1, ["", [], []], [{"t": "Str", "c": "A"}]]}, {"t": "Div", "c": [["", ["columns"], [["align", "top"]]], [{"t": "Div", "c": [["", ["column"], [["align", "top"]]], [{"t": "Para", "c": [{"t": "Str", "c": "l"}]}]]}, {"t": "Div", "c": [["", ["column"], [["align", "bottom"], ["width", "3cm"]]], [{"t": "Para", "c": [{"t": "Str", "c": "r"}]}]]}]]}]}"###;
    let expected = r###"\begin{frame}{A}
\begin{columns}[T]
\begin{column}[T]{0.48\linewidth}
l
\end{column}

\begin{column}[b]{3cm\linewidth}
r
\end{column}
\end{columns}
\end{frame}"###;
    assert_eq!(
        render(input, "beamer", |options| {
            let _ = &options;
        }),
        expected
    );
}

#[test]
fn beamer_columns_unknown_align() {
    let input = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Header", "c": [1, ["", [], []], [{"t": "Str", "c": "A"}]]}, {"t": "Div", "c": [["", ["columns"], [["align", "weird"]]], [{"t": "Div", "c": [["", ["column"], [["align", "center"]]], [{"t": "Para", "c": [{"t": "Str", "c": "l"}]}]]}]]}]}"###;
    let expected = r###"\begin{frame}{A}
\begin{columns}[weird]
\begin{column}[c]{0.48\linewidth}
l
\end{column}
\end{columns}
\end{frame}"###;
    assert_eq!(
        render(input, "beamer", |options| {
            let _ = &options;
        }),
        expected
    );
}

#[test]
fn beamer_heading_in_div() {
    let input = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Div", "c": [["", ["x"], []], [{"t": "Header", "c": [1, ["", [], []], [{"t": "Str", "c": "A"}]]}, {"t": "Para", "c": [{"t": "Str", "c": "x"}]}]]}]}"###;
    let expected = r###"\begin{frame}{A}
x
\end{frame}"###;
    assert_eq!(
        render(input, "beamer", |options| {
            let _ = &options;
        }),
        expected
    );
}

#[test]
fn beamer_part_division() {
    let input = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Header", "c": [1, ["", [], []], [{"t": "Str", "c": "a"}]]}, {"t": "Header", "c": [2, ["", [], []], [{"t": "Str", "c": "b"}]]}, {"t": "Header", "c": [3, ["", [], []], [{"t": "Str", "c": "c"}]]}, {"t": "Header", "c": [4, ["", [], []], [{"t": "Str", "c": "d"}]]}, {"t": "Header", "c": [5, ["", [], []], [{"t": "Str", "c": "e"}]]}, {"t": "Header", "c": [6, ["", [], []], [{"t": "Str", "c": "f"}]]}]}"###;
    let expected = r###"\part{a}

\section{b}

\subsection{c}

\subsubsection{d}

\paragraph{e}

\begin{frame}{f}
\end{frame}"###;
    assert_eq!(
        render(input, "beamer", |options| {
            let _ = &options;
            options.top_level_division = TopLevelDivision::TopLevelPart;
        }),
        expected
    );
}

#[test]
fn beamer_chapter_division() {
    let input = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Header", "c": [1, ["", [], []], [{"t": "Str", "c": "a"}]]}, {"t": "Header", "c": [2, ["", [], []], [{"t": "Str", "c": "b"}]]}, {"t": "Header", "c": [3, ["", [], []], [{"t": "Str", "c": "c"}]]}, {"t": "Header", "c": [4, ["", [], []], [{"t": "Str", "c": "d"}]]}, {"t": "Header", "c": [5, ["", [], []], [{"t": "Str", "c": "e"}]]}, {"t": "Header", "c": [6, ["", [], []], [{"t": "Str", "c": "f"}]]}]}"###;
    let expected = r###"\part{a}

\section{b}

\subsection{c}

\subsubsection{d}

\paragraph{e}

\begin{frame}{f}
\end{frame}"###;
    assert_eq!(
        render(input, "beamer", |options| {
            let _ = &options;
            options.top_level_division = TopLevelDivision::TopLevelChapter;
        }),
        expected
    );
}

#[test]
fn beamer_minimum_heading_level() {
    let input = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Header", "c": [1, ["", [], []], [{"t": "Str", "c": "A"}]]}, {"t": "Para", "c": [{"t": "Str", "c": "x"}]}, {"t": "Header", "c": [-9223372036854775808, ["", [], []], [{"t": "Str", "c": "B"}]]}, {"t": "Para", "c": [{"t": "Str", "c": "y"}]}]}"###;
    let expected = r###"\begin{frame}
\begin{block}{A}
x
\end{block}
\end{frame}

\begin{frame}{B}
y
\end{frame}"###;
    assert_eq!(
        render(input, "beamer", |options| {
            let _ = &options;
        }),
        expected
    );
}

#[test]
fn beamer_code_in_image_description_is_fragile() {
    let input = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Image", "c": [["", [], []], [{"t": "Code", "c": [["", [], []], "c"]}], ["a.png", ""]]}]}]}"###;
    let expected = r###"\begin{frame}[fragile]
\pandocbounded{\includegraphics[keepaspectratio,alt={c}]{a.png}}
\end{frame}"###;
    assert_eq!(
        render(input, "beamer", |options| {
            let _ = &options;
        }),
        expected
    );
}

#[test]
fn beamer_quote_with_definition_list_is_incremental() {
    let input = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "BlockQuote", "c": [{"t": "DefinitionList", "c": [[[{"t": "Str", "c": "t"}], [[{"t": "Plain", "c": [{"t": "Str", "c": "d"}]}]]]]}]}]}"###;
    let expected = r###"\begin{frame}
\begin{description}[<+->]
\tightlist
\item[t]
d
\end{description}
\end{frame}"###;
    assert_eq!(
        render(input, "beamer", |options| {
            let _ = &options;
        }),
        expected
    );
}

#[test]
fn beamer_note_in_note() {
    let input = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Para", "c": [{"t": "Str", "c": "a"}, {"t": "Note", "c": [{"t": "Para", "c": [{"t": "Str", "c": "x"}, {"t": "Note", "c": [{"t": "Para", "c": [{"t": "Str", "c": "in"}]}]}]}]}]}]}"###;
    let expected = r###"\begin{frame}
a\footnote<\value{beamerpauses}->[frame]{x\pandocfootnotemark{1}}
\pandocfootnotetext{1}{in}
\end{frame}"###;
    assert_eq!(
        render(input, "beamer", |options| {
            let _ = &options;
        }),
        expected
    );
}

#[test]
fn beamer_notes_div_has_no_anchor() {
    let input = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Div", "c": [["n", ["notes"], []], [{"t": "Para", "c": [{"t": "Str", "c": "word"}, {"t": "Space"}]}]]}]}"###;
    let expected = r###"\begin{frame}
\note{word }
\end{frame}"###;
    assert_eq!(
        render(input, "beamer", |options| {
            let _ = &options;
        }),
        expected
    );
}

#[test]
fn beamer_note_in_an_incremental_list() {
    let input = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Header", "c": [2, ["", [], []], [{"t": "Str", "c": "S"}]]}, {"t": "BlockQuote", "c": [{"t": "BulletList", "c": [[{"t": "Plain", "c": [{"t": "Str", "c": "a"}, {"t": "Note", "c": [{"t": "Para", "c": [{"t": "Str", "c": "n"}]}]}]}]]}]}]}"###;
    let expected = r###"\begin{frame}{S}
\begin{itemize}[<+->]
\tightlist
\item
  a\footnote<.->[frame]{n}
\end{itemize}
\end{frame}"###;
    assert_eq!(
        render(input, "beamer", |options| {
            let _ = &options;
        }),
        expected
    );
}

#[test]
fn beamer_frame_title_starts_with_a_line_break() {
    let input = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Header", "c": [2, ["", [], []], [{"t": "Space"}, {"t": "LineBreak"}, {"t": "Str", "c": "x"}]]}, {"t": "Para", "c": [{"t": "Str", "c": "y"}]}]}"###;
    let expected = r###"\begin{frame}{ \strut \\
x}
y
\end{frame}"###;
    assert_eq!(
        render(input, "beamer", |options| {
            let _ = &options;
        }),
        expected
    );
}

#[test]
fn beamer_section_div_attributes() {
    let input = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Div", "c": [["d", ["shrink"], [["label", "L"]]], [{"t": "Header", "c": [1, ["hid", ["plain"], [["label", "M"]]], [{"t": "Str", "c": "T"}]]}, {"t": "Para", "c": [{"t": "Str", "c": "x"}]}]]}]}"###;
    let expected = r###"\begin{frame}[plain,shrink,label=M]{T}
\protect\phantomsection\label{d}
x
\end{frame}"###;
    assert_eq!(
        render(input, "beamer", |options| {
            let _ = &options;
        }),
        expected
    );
}

#[test]
fn beamer_section_div_with_a_subsection() {
    let input = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Div", "c": [["d", [], []], [{"t": "Header", "c": [1, ["", [], []], [{"t": "Str", "c": "T"}]]}, {"t": "Header", "c": [2, ["", [], []], [{"t": "Str", "c": "U"}]]}, {"t": "Para", "c": [{"t": "Str", "c": "x"}]}]]}]}"###;
    let expected = r###"\section{T}\label{d}

\begin{frame}{U}
x
\end{frame}"###;
    assert_eq!(
        render(input, "beamer", |options| {
            let _ = &options;
        }),
        expected
    );
}

#[test]
fn beamer_section_div_after_a_frame() {
    let input = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Header", "c": [1, ["", [], []], [{"t": "Str", "c": "T"}]]}, {"t": "Para", "c": [{"t": "Str", "c": "a"}]}, {"t": "Div", "c": [["d", [], []], [{"t": "Header", "c": [1, ["", [], []], [{"t": "Str", "c": "T"}]]}, {"t": "Para", "c": [{"t": "Str", "c": "x"}]}]]}]}"###;
    let expected = r###"\begin{frame}{T}
a
\end{frame}

\begin{frame}{T}
\protect\phantomsection\label{d}
x
\end{frame}"###;
    assert_eq!(
        render(input, "beamer", |options| {
            let _ = &options;
        }),
        expected
    );
}

#[test]
fn beamer_code_in_a_note_in_an_image_description() {
    let input = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Header", "c": [1, ["", [], []], [{"t": "Str", "c": "T"}]]}, {"t": "Para", "c": [{"t": "Image", "c": [["", [], []], [{"t": "Note", "c": [{"t": "Para", "c": [{"t": "Image", "c": [["", [], []], [{"t": "Code", "c": [["", [], []], "c"]}], ["b.png", ""]]}]}]}], ["a.png", ""]]}]}]}"###;
    let expected = r###"\begin{frame}[fragile]{T}
\pandocbounded{\includegraphics[keepaspectratio,alt={}]{a.png}}
\end{frame}"###;
    assert_eq!(
        render(input, "beamer", |options| {
            let _ = &options;
        }),
        expected
    );
}

#[test]
fn beamer_code_block_in_a_note_in_an_image_description() {
    let input = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Header", "c": [1, ["", [], []], [{"t": "Str", "c": "T"}]]}, {"t": "Para", "c": [{"t": "Image", "c": [["", [], []], [{"t": "Note", "c": [{"t": "CodeBlock", "c": [["", [], []], "c"]}]}], ["a.png", ""]]}]}]}"###;
    let expected = r###"\begin{frame}[fragile]{T}
\pandocbounded{\includegraphics[keepaspectratio,alt={}]{a.png}}
\end{frame}"###;
    assert_eq!(
        render(input, "beamer", |options| {
            let _ = &options;
        }),
        expected
    );
}

#[test]
fn beamer_div_with_two_sections() {
    let input = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Div", "c": [["d", [], []], [{"t": "Header", "c": [1, ["", [], []], [{"t": "Str", "c": "T"}]]}, {"t": "Para", "c": [{"t": "Str", "c": "x"}]}, {"t": "Header", "c": [1, ["", [], []], [{"t": "Str", "c": "U"}]]}, {"t": "Para", "c": [{"t": "Str", "c": "y"}]}]]}, {"t": "Para", "c": [{"t": "Str", "c": "z"}]}]}"###;
    let expected = r###"\protect\phantomsection\label{d}
\begin{frame}{T}
x
\end{frame}

\begin{frame}{U}
y
\end{frame}

z"###;
    assert_eq!(
        render(input, "beamer", |options| {
            let _ = &options;
        }),
        expected
    );
}

#[test]
fn beamer_div_with_a_paragraph_before_a_section() {
    let input = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Div", "c": [["d", [], []], [{"t": "Para", "c": [{"t": "Str", "c": "a"}]}, {"t": "Header", "c": [1, ["", [], []], [{"t": "Str", "c": "T"}]]}, {"t": "Para", "c": [{"t": "Str", "c": "x"}]}]]}]}"###;
    let expected = r###"\begin{frame}
\protect\phantomsection\label{d}
a

\begin{frame}{T}
x
\end{frame}
\end{frame}"###;
    assert_eq!(
        render(input, "beamer", |options| {
            let _ = &options;
        }),
        expected
    );
}

#[test]
fn beamer_div_after_a_frame() {
    let input = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Header", "c": [1, ["", [], []], [{"t": "Str", "c": "S"}]]}, {"t": "Para", "c": [{"t": "Str", "c": "s"}]}, {"t": "Div", "c": [["d", [], []], [{"t": "Para", "c": [{"t": "Str", "c": "a"}]}, {"t": "Header", "c": [1, ["", [], []], [{"t": "Str", "c": "T"}]]}, {"t": "Para", "c": [{"t": "Str", "c": "x"}]}]]}]}"###;
    let expected = r###"\begin{frame}{S}
s

\protect\phantomsection\label{d}
a

\begin{frame}{T}
x
\end{frame}
\end{frame}"###;
    assert_eq!(
        render(input, "beamer", |options| {
            let _ = &options;
        }),
        expected
    );
}

#[test]
fn beamer_div_starts_below_the_slide_level() {
    let input = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Div", "c": [["d", [], []], [{"t": "Header", "c": [2, ["", [], []], [{"t": "Str", "c": "T"}]]}, {"t": "Header", "c": [1, ["", [], []], [{"t": "Str", "c": "U"}]]}, {"t": "Para", "c": [{"t": "Str", "c": "x"}]}]]}]}"###;
    let expected = r###"\begin{frame}
\protect\phantomsection\label{d}
\begin{block}{T}
\end{block}

\begin{frame}{U}
x
\end{frame}
\end{frame}"###;
    assert_eq!(
        render(input, "beamer", |options| {
            let _ = &options;
        }),
        expected
    );
}

#[test]
fn beamer_blocks_after_a_div_in_a_section() {
    let input = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Header", "c": [1, ["", [], []], [{"t": "Str", "c": "S"}]]}, {"t": "Header", "c": [2, ["", [], []], [{"t": "Str", "c": "R"}]]}, {"t": "Para", "c": [{"t": "Str", "c": "s"}]}, {"t": "Div", "c": [["d", [], []], [{"t": "Header", "c": [2, ["", [], []], [{"t": "Str", "c": "T"}]]}, {"t": "Para", "c": [{"t": "Str", "c": "x"}]}, {"t": "Header", "c": [2, ["", [], []], [{"t": "Str", "c": "U"}]]}, {"t": "Para", "c": [{"t": "Str", "c": "y"}]}]]}, {"t": "Para", "c": [{"t": "Str", "c": "z"}]}]}"###;
    let expected = r###"\section{S}

\begin{frame}{R}
s
\end{frame}

\protect\phantomsection\label{d}
\begin{frame}{T}
x
\end{frame}

\begin{frame}{U}
y
\end{frame}

z"###;
    assert_eq!(
        render(input, "beamer", |options| {
            let _ = &options;
        }),
        expected
    );
}

#[test]
fn beamer_rule_in_a_div_is_a_block() {
    let input = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Div", "c": [["d", [], []], [{"t": "Header", "c": [1, ["", [], []], [{"t": "Str", "c": "T"}]]}, {"t": "Para", "c": [{"t": "Str", "c": "x"}]}, {"t": "HorizontalRule"}, {"t": "Para", "c": [{"t": "Str", "c": "w"}]}, {"t": "Header", "c": [1, ["", [], []], [{"t": "Str", "c": "U"}]]}, {"t": "Para", "c": [{"t": "Str", "c": "y"}]}]]}]}"###;
    let expected = r###"\protect\phantomsection\label{d}
\begin{frame}{T}
x

\begin{center}\rule{0.5\linewidth}{0.5pt}\end{center}

w
\end{frame}

\begin{frame}{U}
y
\end{frame}"###;
    assert_eq!(
        render(input, "beamer", |options| {
            let _ = &options;
        }),
        expected
    );
}

#[test]
fn beamer_heading_at_the_end_of_a_div() {
    let input = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Div", "c": [["", [], []], [{"t": "Para", "c": [{"t": "Str", "c": "a"}]}, {"t": "Header", "c": [2, ["", [], []], [{"t": "Str", "c": "B"}]]}]]}, {"t": "Para", "c": [{"t": "Str", "c": "y"}]}, {"t": "Header", "c": [3, ["", [], []], [{"t": "Str", "c": "C"}]]}, {"t": "Para", "c": [{"t": "Str", "c": "z"}]}]}"###;
    let expected = r###"\begin{frame}
a

\subsection{B}

y
\end{frame}

\begin{frame}{C}
z
\end{frame}"###;
    assert_eq!(
        render(input, "beamer", |options| {
            let _ = &options;
        }),
        expected
    );
}

#[test]
fn beamer_heading_in_a_block_quote() {
    let input = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "BlockQuote", "c": [{"t": "Header", "c": [1, ["", [], []], [{"t": "Str", "c": "A"}]]}, {"t": "Para", "c": [{"t": "Str", "c": "x"}]}]}, {"t": "Header", "c": [2, ["", [], []], [{"t": "Str", "c": "B"}]]}, {"t": "Para", "c": [{"t": "Str", "c": "y"}]}]}"###;
    let expected = r###"\begin{frame}
\begin{quote}
\mbox{}%
\section{A}

x
\end{quote}
\end{frame}

\begin{frame}{B}
y
\end{frame}"###;
    assert_eq!(
        render(input, "beamer", |options| {
            let _ = &options;
        }),
        expected
    );
}

#[test]
fn beamer_blocks_after_a_section_div() {
    let input = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Div", "c": [["d", [], []], [{"t": "Header", "c": [1, ["", [], []], [{"t": "Str", "c": "T"}]]}, {"t": "Para", "c": [{"t": "Str", "c": "x"}]}]]}, {"t": "Para", "c": [{"t": "Str", "c": "z"}]}]}"###;
    let expected = r###"\begin{frame}{T}
\protect\phantomsection\label{d}
x
\end{frame}

z"###;
    assert_eq!(
        render(input, "beamer", |options| {
            let _ = &options;
        }),
        expected
    );
}

#[test]
fn beamer_code_after_a_section_div() {
    let input = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Div", "c": [["", [], []], [{"t": "Header", "c": [2, ["", [], []], [{"t": "Str", "c": "B"}]]}]]}, {"t": "CodeBlock", "c": [["", [], []], "c"]}]}"###;
    let expected = r###"\subsection{B}

\begin{verbatim}
c
\end{verbatim}"###;
    assert_eq!(
        render(input, "beamer", |options| {
            let _ = &options;
        }),
        expected
    );
}

#[test]
fn beamer_columns_only_text_width() {
    let input = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Header", "c": [2, ["", [], []], [{"t": "Str", "c": "S"}]]}, {"t": "Div", "c": [["", ["columns", "onlytextwidth"], [["totalwidth", "5cm"]]], [{"t": "Div", "c": [["", ["column"], []], [{"t": "Para", "c": [{"t": "Str", "c": "a"}]}]]}]]}]}"###;
    let expected = r###"\begin{frame}{S}
\begin{columns}[T,totalwidth=5cm,onlytextwidth]
\begin{column}{0.48\linewidth}
a
\end{column}
\end{columns}
\end{frame}"###;
    assert_eq!(
        render(input, "beamer", |options| {
            let _ = &options;
        }),
        expected
    );
}

#[test]
fn beamer_language_of_a_section_div() {
    let input = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Div", "c": [["", [], [["lang", "fr"]]], [{"t": "Header", "c": [1, ["", [], []], [{"t": "Str", "c": "x"}]]}, {"t": "Para", "c": [{"t": "Str", "c": "x"}]}]]}]}"###;
    let expected = r###"\begin{frame}{x}
\begin{otherlanguage}{french}

x

\end{otherlanguage}
\end{frame}"###;
    assert_eq!(
        render(input, "beamer", |options| {
            let _ = &options;
        }),
        expected
    );
}

#[test]
fn beamer_direction_of_a_slide_div() {
    let input = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Div", "c": [["", [], [["lang", "fr"], ["dir", "rtl"]]], [{"t": "Header", "c": [2, ["", [], []], [{"t": "Str", "c": "x"}]]}, {"t": "Para", "c": [{"t": "Str", "c": "x"}]}]]}]}"###;
    let expected = r###"\begin{frame}{x}
\begin{RTL}
\begin{otherlanguage}{french}

x

\end{otherlanguage}
\end{RTL}
\end{frame}"###;
    assert_eq!(
        render(input, "beamer", |options| {
            let _ = &options;
        }),
        expected
    );
}

#[test]
fn beamer_language_of_a_section_above_slides() {
    let input = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Div", "c": [["", [], [["lang", "fr"]]], [{"t": "Header", "c": [1, ["", [], []], [{"t": "Str", "c": "S"}]]}, {"t": "Header", "c": [2, ["", [], []], [{"t": "Str", "c": "x"}]]}, {"t": "Para", "c": [{"t": "Str", "c": "x"}]}]]}]}"###;
    let expected = r###"\begin{otherlanguage}{french}

\section{S}

\begin{frame}{x}
x
\end{frame}

\end{otherlanguage}"###;
    assert_eq!(
        render(input, "beamer", |options| {
            let _ = &options;
        }),
        expected
    );
}

#[test]
fn beamer_language_of_a_block() {
    let input = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Header", "c": [1, ["", [], []], [{"t": "Str", "c": "S"}]]}, {"t": "Div", "c": [["", [], [["lang", "fr"]]], [{"t": "Header", "c": [3, ["", [], []], [{"t": "Str", "c": "x"}]]}, {"t": "Para", "c": [{"t": "Str", "c": "x"}]}]]}]}"###;
    let expected = r###"\begin{frame}{S}
\begin{otherlanguage}{french}

\begin{block}{x}
x
\end{block}

\end{otherlanguage}
\end{frame}"###;
    assert_eq!(
        render(input, "beamer", |options| {
            let _ = &options;
        }),
        expected
    );
}

#[test]
fn beamer_notes_div_with_a_heading() {
    let input = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Div", "c": [["", ["notes"], []], [{"t": "Para", "c": [{"t": "Str", "c": "x"}]}, {"t": "Header", "c": [1, ["", [], []], [{"t": "Str", "c": "x"}]]}]]}]}"###;
    let expected = r###"\begin{frame}
\note{x

\section{x}}
\end{frame}"###;
    assert_eq!(
        render(input, "beamer", |options| {
            let _ = &options;
        }),
        expected
    );
}

#[test]
fn beamer_nested_divs_with_a_section() {
    let input = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Div", "c": [["", [], []], [{"t": "Div", "c": [["", [], []], [{"t": "Header", "c": [1, ["", [], []], [{"t": "Str", "c": "x"}]]}, {"t": "Para", "c": [{"t": "Str", "c": "x"}]}]]}]]}]}"###;
    let expected = r###"\begin{frame}
\end{frame}

\begin{frame}{x}
x
\end{frame}"###;
    assert_eq!(
        render(input, "beamer", |options| {
            let _ = &options;
        }),
        expected
    );
}

#[test]
fn beamer_heading_in_a_column() {
    let input = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Header", "c": [2, ["", [], []], [{"t": "Str", "c": "Slide"}]]}, {"t": "Div", "c": [["", ["columns"], []], [{"t": "Div", "c": [["", ["column"], []], [{"t": "Header", "c": [3, ["", [], []], [{"t": "Str", "c": "Left"}]]}, {"t": "Para", "c": [{"t": "Str", "c": "text"}]}]]}]]}]}"###;
    let expected = r###"\begin{frame}{Slide}
\begin{columns}[T]
\begin{column}{0.48\linewidth}
\begin{block}{Left}
text
\end{block}
\end{column}
\end{columns}
\end{frame}"###;
    assert_eq!(
        render(input, "beamer", |options| {
            let _ = &options;
        }),
        expected
    );
}

#[test]
fn beamer_slide_in_a_column() {
    let input = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Header", "c": [2, ["", [], []], [{"t": "Str", "c": "Slide"}]]}, {"t": "Div", "c": [["", ["columns"], []], [{"t": "Div", "c": [["", ["column"], []], [{"t": "Header", "c": [2, ["", [], []], [{"t": "Str", "c": "Left"}]]}, {"t": "Para", "c": [{"t": "Str", "c": "text"}]}]]}]]}]}"###;
    let expected = r###"\begin{frame}{Slide}
\end{frame}

\begin{columns}[T]
\begin{column}{0.48\linewidth}
\begin{frame}{Left}
text
\end{frame}
\end{column}
\end{columns}"###;
    assert_eq!(
        render(input, "beamer", |options| {
            let _ = &options;
        }),
        expected
    );
}

#[test]
fn beamer_section_div_with_two_identifiers() {
    let input = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Div", "c": [["sec-a", ["c"], []], [{"t": "Header", "c": [1, ["div-section", [], []], [{"t": "Str", "c": "Div section"}]]}, {"t": "Para", "c": [{"t": "Str", "c": "Text."}]}]]}]}"###;
    let expected = r###"\protect\phantomsection\label{sec-a}
\section{Div section}\label{div-section}

\begin{frame}[c]{Div section}
Text.
\end{frame}"###;
    assert_eq!(
        render(input, "beamer", |options| {
            let _ = &options;
            options.slide_level = Some(2);
        }),
        expected
    );
}

#[test]
fn beamer_div_of_two_slides_under_a_section() {
    let input = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Header", "c": [1, ["", [], []], [{"t": "Str", "c": "A"}]]}, {"t": "Div", "c": [["d1", [], []], [{"t": "Header", "c": [2, ["", [], []], [{"t": "Str", "c": "B"}]]}, {"t": "Para", "c": [{"t": "Str", "c": "x"}]}, {"t": "Header", "c": [2, ["", [], []], [{"t": "Str", "c": "C"}]]}, {"t": "Para", "c": [{"t": "Str", "c": "y"}]}]]}, {"t": "Div", "c": [["d2", [], []], [{"t": "Para", "c": [{"t": "Str", "c": "Text."}]}]]}]}"###;
    let expected = r###"\section{A}

\begin{frame}{A}
\protect\phantomsection\label{d1}
\begin{frame}{B}
x
\end{frame}

\begin{frame}{C}
y
\end{frame}

\protect\phantomsection\label{d2}
Text.
\end{frame}"###;
    assert_eq!(
        render(input, "beamer", |options| {
            let _ = &options;
            options.slide_level = Some(2);
        }),
        expected
    );
}

#[test]
fn beamer_notes_div_with_a_slide_heading() {
    let input = r###"{"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [{"t": "Header", "c": [2, ["", [], []], [{"t": "Str", "c": "S"}]]}, {"t": "Para", "c": [{"t": "Str", "c": "x"}]}, {"t": "Div", "c": [["", ["notes"], []], [{"t": "Header", "c": [2, ["", [], []], [{"t": "Str", "c": "N"}]]}, {"t": "Para", "c": [{"t": "Str", "c": "text"}]}]]}]}"###;
    let expected = r###"\subsection{S}

\begin{frame}{S}
x
\end{frame}

\note{\subsection{N}

\begin{frame}{N}
text
\end{frame}}"###;
    assert_eq!(
        render(input, "beamer", |options| {
            let _ = &options;
            options.slide_level = Some(3);
        }),
        expected
    );
}
