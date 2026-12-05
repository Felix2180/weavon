#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use weavon_ast::{Attr, Block, Inline, Pandoc};
use weavon_core::{Context, PureHost};

use super::*;

fn assert_svg(svg: &str) {
    assert!(
        svg.starts_with("<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\""),
        "{svg}"
    );
    assert!(svg.contains(" role=\"img\""));
    assert!(svg.ends_with("</svg>"));
    assert!(
        !svg.contains("\n\n"),
        "a blank line ends a Markdown HTML block"
    );
    assert!(!svg.contains("NaN") && !svg.contains("inf"), "{svg}");
    for tag in ["svg", "text"] {
        let open =
            svg.matches(&format!("<{tag} ")).count() + svg.matches(&format!("<{tag}>")).count();
        let close = svg.matches(&format!("</{tag}>")).count();
        assert_eq!(open, close, "<{tag}> in {svg}");
    }
}

fn render_inline(spec: &str) -> String {
    let mut ctx = Context::pure();
    render_chart_svg(spec, &ChartOptions::default(), &mut ctx)
        .unwrap_or_else(|err| panic!("chart failed: {err}"))
}

fn code_block(class: &str, text: &str) -> Block {
    Block::code_block(
        Attr {
            id: Default::default(),
            classes: vec![class.into()],
            attributes: Vec::new(),
        },
        text.into(),
    )
}

#[test]
fn bar_chart_multi_series_legend_and_negative_values() {
    let spec = r#"
type: bar
title: Quarterly Net Income
x_label: Quarter
y_label: USD (M)
labels: [Q1, Q2, Q3, Q4]
series:
  - name: "2025"
    values: [12, -5, 18, 24]
  - name: "2026"
    values: [16, 4, -8, 31]
"#;
    let svg = render_inline(spec);
    assert_svg(&svg);
    for expected in [
        "Quarterly Net Income",
        "Quarter",
        "USD (M)",
        ">Q1<",
        ">Q4<",
        ">2025<",
        ">2026<",
        ">0<",
        "#0072B2",
        "#E69F00",
    ] {
        assert!(svg.contains(expected), "{expected}: {svg}");
    }
    // 8 bars + backdrop + 2 legend swatches = at least 11 rects.
    assert!(svg.matches("<rect ").count() >= 11, "{svg}");
}

#[test]
fn line_chart_multi_series_markers_and_json_spec() {
    let spec = r#"{
        "type": "line",
        "title": "Latency",
        "x_label": "Build",
        "y_label": "ms",
        "labels": ["v1", "v2", "v3", "v4"],
        "series": [
            {"name": "p50", "values": [12.5, 11.0, 9.8, 8.4]},
            {"name": "p99", "values": [48.2, 44.0, 39.5, 31.0]}
        ]
    }"#;
    let svg = render_inline(spec);
    assert_svg(&svg);
    assert!(svg.contains("Latency"));
    assert!(svg.contains(">p50<"));
    assert!(svg.contains(">p99<"));
    assert_eq!(svg.matches("<path d=\"M").count(), 2, "{svg}");
    // 8 data markers + 2 legend dots.
    assert_eq!(svg.matches("<circle ").count(), 10, "{svg}");
}

#[test]
fn scatter_plot_numeric_axes_and_multiple_series() {
    let spec = r#"
type: scatter
title: Height vs Weight
x_label: Height (cm)
y_label: Weight (kg)
series:
  - name: Group A
    points: [[160, 58], [170, 68], [180, 77]]
  - name: Group B
    points:
      - { x: 165, y: 63 }
      - { x: 175, y: 74 }
"#;
    let svg = render_inline(spec);
    assert_svg(&svg);
    assert!(svg.contains("Height vs Weight"));
    assert!(svg.contains(">Group A<"));
    assert!(svg.contains(">Group B<"));
    // 5 scatter points + 2 legend dots.
    assert_eq!(svg.matches("<circle ").count(), 7, "{svg}");
}

#[test]
fn area_chart_fills_translucent_polygons_under_lines() {
    let spec = r#"
type: area
title: Active Users
labels: [Jan, Feb, Mar, Apr]
series:
  - name: Free
    values: [120, 180, 240, 310]
  - name: Pro
    values: [40, 65, 95, 140]
"#;
    let svg = render_inline(spec);
    assert_svg(&svg);
    assert!(svg.contains("Active Users"));
    assert_eq!(svg.matches("fill-opacity=\"0.22\"").count(), 2, "{svg}");
    assert_eq!(svg.matches("stroke-width=\"2.2\"").count(), 2, "{svg}");
}

#[test]
fn data_map_and_row_object_shorthands_work() {
    let map_svg = render_inline(
        r#"
type: bar
title: Languages
data:
  Rust: 42
  Python: 35
  Go: 21
"#,
    );
    assert_svg(&map_svg);
    assert!(map_svg.contains(">Rust<"));
    assert!(map_svg.contains(">Python<"));

    let rows_svg = render_inline(
        r#"
type: line
x: month
y: [rev, cost]
data:
  - { month: Jan, rev: 100, cost: 60 }
  - { month: Feb, rev: 130, cost: 72 }
"#,
    );
    assert_svg(&rows_svg);
    assert!(rows_svg.contains(">Jan<"));
    assert!(rows_svg.contains(">rev<"));
    assert!(rows_svg.contains(">cost<"));
}

#[test]
fn malicious_color_and_xss_labels_are_sanitized() {
    let spec = r##"
type: bar
title: "<script>alert(1)</script> {expr}"
labels: ["A & B", "<img src=x>"]
series:
  - name: "S1"
    color: "#ff0000\" onload=\"alert(1)"
    values: [10, 20]
"##;
    let svg = render_inline(spec);
    assert_svg(&svg);
    assert!(!svg.contains("<script>"));
    assert!(!svg.contains("onload="));
    assert!(svg.contains("&lt;script&gt;alert(1)&lt;/script&gt; &#123;expr&#125;"));
    // Invalid color falls back to safe palette color.
    assert!(svg.contains("#0072B2"));
}

#[test]
fn nice_step_uses_1_2_5_multiples() {
    assert_eq!(render::nice_step(0.13), 0.2);
    assert_eq!(render::nice_step(3.1), 5.0);
    assert_eq!(render::nice_step(18.0), 20.0);
    assert_eq!(render::nice_step(72.0), 100.0);
}

#[test]
fn external_csv_source_renders_and_sandbox_blocks_it() {
    let csv = b"Quarter,North,South\nQ1,12,8\nQ2,19,14\nQ3,25,17\n";
    let mut host = PureHost::default();
    host.files.insert("data.csv".into(), csv.to_vec());
    let mut ctx = Context::new(Box::new(host));

    let spec = "type: bar\ntitle: Regional Sales\nsource: data.csv\n";
    let svg = render_chart_svg(spec, &ChartOptions::default(), &mut ctx).unwrap();
    assert_svg(&svg);
    assert!(svg.contains("Regional Sales"));
    assert!(svg.contains(">Q1<"));
    assert!(svg.contains(">North<"));
    assert!(svg.contains(">South<"));

    // Sandboxed host MUST reject external `source:` cleanly.
    let mut inner = PureHost::sandboxed();
    inner.files.insert("data.csv".into(), csv.to_vec());
    let mut sandbox_ctx = Context::new(Box::new(inner));
    let err = render_chart_svg(spec, &ChartOptions::default(), &mut sandbox_ctx).unwrap_err();
    assert!(err.contains("sandbox"), "{err}");

    // Path traversal outside root is rejected.
    let mut trav_host = PureHost::default();
    trav_host.files.insert("secret.csv".into(), csv.to_vec());
    let mut trav_ctx = Context::new(Box::new(trav_host));
    let opts = ChartOptions {
        base_dir: Some("docs".to_owned()),
        ..ChartOptions::default()
    };
    let err =
        render_chart_svg("type: bar\nsource: ../secret.csv\n", &opts, &mut trav_ctx).unwrap_err();
    assert!(err.contains("outside the allowed root"), "{err}");
}

#[cfg(feature = "format-office")]
#[test]
fn external_xlsx_source_supports_sheet_and_range() {
    let xlsx = minimal_xlsx();
    let mut host = PureHost::default();
    host.files.insert("metrics.xlsx".into(), xlsx);
    let mut ctx = Context::new(Box::new(host));

    let spec =
        "type: line\ntitle: Excel Trend\nsource: metrics.xlsx\nsheet: Metrics\nrange: A1:C4\n";
    let svg = render_chart_svg(spec, &ChartOptions::default(), &mut ctx).unwrap();
    assert_svg(&svg);
    assert!(svg.contains("Excel Trend"));
    assert!(svg.contains(">Alpha<"));
    assert!(svg.contains(">Q1<"));
    assert!(svg.contains(">Q2<"));
}

#[test]
fn expand_charts_handles_valid_invalid_and_media_bag_outputs() {
    let valid = code_block(
        "chart",
        "type: bar\nlabels: [A, B]\nseries:\n  - name: S\n    values: [3, 7]\n",
    );
    let alt_class = code_block(
        "weavon-chart",
        "type: scatter\nseries:\n  - name: P\n    points: [[1, 2], [3, 4]]\n",
    );
    let broken = code_block("chart", "type: pie\ndata: [1, 2, 3]\n");
    let empty = code_block("chart", "   \n");
    let normal = code_block("rust", "fn main() {}");

    let mut doc = Pandoc {
        meta: Default::default(),
        blocks: vec![
            valid,
            alt_class,
            broken.clone(),
            empty.clone(),
            normal.clone(),
        ],
    };
    let mut ctx = Context::pure();
    let options = ChartOptions {
        output: DiagramOutput::MediaBagSvg,
        ..ChartOptions::default()
    };
    let stats = expand_charts(&mut doc, &options, &mut ctx).unwrap();
    assert_eq!(
        stats,
        ChartStats {
            rendered: 2,
            unsupported: 2
        }
    );
    // First two became Para(Image("media/chart-*.svg")) and populated context.media.
    for idx in [0, 1] {
        let Block::Para(inlines) = &doc.blocks[idx] else {
            panic!("expected Para at {idx}, got {:?}", doc.blocks[idx]);
        };
        let Inline::Image(img) = &inlines[0] else {
            panic!("expected Image at {idx}");
        };
        assert!(img.2.url.starts_with("media/chart-"), "{}", img.2.url);
        let item = ctx.media.get(img.2.url.as_str()).unwrap();
        assert_eq!(item.mime_type, "image/svg+xml");
        assert!(item.contents.starts_with(b"<svg "));
    }
    // Invalid/empty code blocks stay untouched and emit warnings.
    assert_eq!(doc.blocks[2], broken);
    assert_eq!(doc.blocks[3], empty);
    assert_eq!(doc.blocks[4], normal);
    let codes: Vec<&str> = ctx.diagnostics().iter().map(|d| d.code.as_str()).collect();
    assert_eq!(codes, ["W_CHART_UNSUPPORTED", "W_CHART_UNSUPPORTED"]);
}

#[test]
fn series_and_row_limits_prevent_dos() {
    let opts = ChartOptions {
        max_series: 2,
        max_rows: 3,
        ..ChartOptions::default()
    };
    let mut ctx = Context::pure();
    let err = render_chart_svg(
        "type: bar\nlabels: [a, b, c, d]\nseries:\n  - values: [1, 2, 3, 4]\n",
        &opts,
        &mut ctx,
    )
    .unwrap_err();
    assert!(err.contains("limit"), "{err}");

    let err = render_chart_svg(
        "type: line\nseries:\n  - values: [1]\n  - values: [2]\n  - values: [3]\n",
        &opts,
        &mut ctx,
    )
    .unwrap_err();
    assert!(err.contains("series limit"), "{err}");
}

#[cfg(feature = "format-office")]
fn minimal_xlsx() -> Vec<u8> {
    const RELS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
    const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    const S: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";

    let root_rels = format!(
        r#"<Relationships xmlns="{RELS}"><Relationship Id="rId1" Type="{R}/officeDocument" Target="xl/workbook.xml"/></Relationships>"#
    );
    let workbook = format!(
        r#"<workbook xmlns="{S}" xmlns:r="{R}"><sheets><sheet name="Metrics" r:id="rId1"/></sheets></workbook>"#
    );
    let wb_rels = format!(
        r#"<Relationships xmlns="{RELS}"><Relationship Id="rId1" Type="{R}/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#
    );
    let sheet1 = format!(
        r#"<worksheet xmlns="{S}"><sheetData>
        <row><c r="A1" t="inlineStr"><is><t>Item</t></is></c><c r="B1" t="inlineStr"><is><t>Q1</t></is></c><c r="C1" t="inlineStr"><is><t>Q2</t></is></c></row>
        <row><c r="A2" t="inlineStr"><is><t>Alpha</t></is></c><c r="B2"><v>10</v></c><c r="C2"><v>20</v></c></row>
        <row><c r="A3" t="inlineStr"><is><t>Beta</t></is></c><c r="B3"><v>35</v></c><c r="C3"><v>45</v></c></row>
        <row><c r="A4" t="inlineStr"><is><t>Gamma</t></is></c><c r="B4"><v>25</v></c><c r="C4"><v>60</v></c></row>
        </sheetData></worksheet>"#
    );
    stored_zip(&[
        ("_rels/.rels", root_rels.as_bytes()),
        ("xl/workbook.xml", workbook.as_bytes()),
        ("xl/_rels/workbook.xml.rels", wb_rels.as_bytes()),
        ("xl/worksheets/sheet1.xml", sheet1.as_bytes()),
    ])
}

#[cfg(feature = "format-office")]
fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

#[cfg(feature = "format-office")]
fn stored_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for &(name, data) in entries {
        let offset = out.len() as u32;
        let crc = crc32(data);
        let len = data.len() as u32;
        let name_bytes = name.as_bytes();
        let name_len = name_bytes.len() as u16;
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&name_len.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(data);
        central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&len.to_le_bytes());
        central.extend_from_slice(&len.to_le_bytes());
        central.extend_from_slice(&name_len.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u32.to_le_bytes());
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name_bytes);
    }
    let cd_offset = out.len() as u32;
    let cd_size = central.len() as u32;
    let count = entries.len() as u16;
    out.extend_from_slice(&central);
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}
