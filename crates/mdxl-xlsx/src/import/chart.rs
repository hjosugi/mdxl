//! Convert native chart series to Mermaid with live ranges when present.
use crate::xml::{self, Node};
fn range(ser: Node, key: &str, owner: &str) -> Option<String> {
    let f = xml::descendant(xml::child(ser, key)?, "f")?.text()?.trim();
    let (sheet, addr) = mdxl_core::refs::split_sheet_ref(f);
    mdxl_core::refs::parse_range(addr)?;
    Some(if sheet.as_deref().is_none_or(|s| s == owner) {
        addr.replace('$', "")
    } else {
        f.to_string()
    })
}
fn cache(ser: Node, key: &str) -> Vec<String> {
    xml::child(ser, key)
        .into_iter()
        .flat_map(|n| n.descendants())
        .filter(|n| n.has_tag_name("pt"))
        .filter_map(|n| xml::child(n, "v").map(xml::text))
        .collect()
}
pub fn mermaid(text: &str, owner: &str) -> Option<String> {
    let doc = xml::parse(text).ok()?;
    let plot = xml::descendant(doc.root_element(), "plotArea")?;
    let chart = xml::elements(plot).find(|n| n.tag_name().name().ends_with("Chart"))?;
    let style = chart.tag_name().name();
    let series = xml::children(chart, "ser").collect::<Vec<_>>();
    let first = *series.first()?;
    if matches!(style, "pieChart" | "doughnutChart" | "pie3DChart") {
        if let (Some(labels), Some(values)) =
            (range(first, "cat", owner), range(first, "val", owner))
            && !labels.contains(' ')
            && !values.contains(' ')
        {
            return Some(format!("pie\n{{{{pie {labels} {values}}}}}"));
        }
        let rows = cache(first, "cat")
            .into_iter()
            .zip(cache(first, "val"))
            .filter_map(|(name, val)| {
                Some(format!("    {:?} : {}", name, val.parse::<f64>().ok()?))
            })
            .collect::<Vec<_>>();
        return (!rows.is_empty()).then(|| format!("pie\n{}", rows.join("\n")));
    }
    let kind = match style {
        "barChart" | "bar3DChart" => "bar",
        "lineChart" | "areaChart" => "line",
        _ => return None,
    };
    let mut lines = vec!["xychart-beta".to_string()];
    if let Some(cat) = range(first, "cat", owner) {
        lines.push(format!("    x-axis {{{{{cat}}}}}"));
    }
    for s in series {
        let values = range(s, "val", owner)
            .map(|v| format!("{{{{{v}}}}}"))
            .or_else(|| {
                let values = cache(s, "val")
                    .into_iter()
                    .map(|v| v.parse::<f64>())
                    .collect::<Result<Vec<_>, _>>()
                    .ok()?;
                (!values.is_empty()).then(|| format!("{values:?}"))
            })?;
        lines.push(format!("    {kind} {values}"));
    }
    Some(lines.join("\n"))
}
