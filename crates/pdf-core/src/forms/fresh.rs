//! Appearances drawn from scratch, for fields without a usable one.
use super::appearance::fonts::{FontPlan, Glyph, Line};
use super::appearance::multiline::Layout;
use super::appearance::{WidgetPlan, lenient_style, number, operation, real};
use super::{Budget, inherited, numeric};
use crate::{Error, PdfDocument, Result};
use lopdf::{
    Dictionary, Document, Object, ObjectId, Stream,
    content::{Content, Operation},
    dictionary,
};
use unicode_segmentation::UnicodeSegmentation;

/// What the document says about the look of a field.
struct Frame {
    /// Size of the upright field, before the page turns it.
    size: [f64; 2],
    matrix: [f64; 6],
    fill: Option<Operation>,
    line: Option<Operation>,
    /// Width of the border; space is kept for it even without a color.
    border: f64,
    underlined: bool,
    round: bool,
}

fn dictionary<'a>(
    document: &'a Document,
    parent: &'a Dictionary,
    key: &[u8],
    budget: &mut Budget,
) -> Option<&'a Dictionary> {
    let value = parent.get(key).ok()?;
    budget.resolve(document, value).ok()?.1.as_dict().ok()
}

fn color(
    document: &Document,
    value: &Object,
    line: bool,
    budget: &mut Budget,
) -> Option<Operation> {
    let values = budget.resolve(document, value).ok()?.1.as_array().ok()?;
    let values = values
        .iter()
        .map(|value| {
            let value = budget.resolve(document, value).ok()?.1;
            number(value).ok().map(|value| real(value.clamp(0.0, 1.0)))
        })
        .collect::<Option<Vec<_>>>()?;
    let name = match (values.len(), line) {
        (1, false) => "g",
        (1, true) => "G",
        (3, false) => "rg",
        (3, true) => "RG",
        (4, false) => "k",
        (4, true) => "K",
        _ => return None,
    };
    Some(Operation::new(name, values))
}

fn frame(document: &Document, widget: &Dictionary, budget: &mut Budget) -> Result<Frame> {
    let rect = numeric::<4>(document, widget.get(b"Rect")?, budget)?.map(f64::from);
    let (width, height) = ((rect[2] - rect[0]).abs(), (rect[3] - rect[1]).abs());
    if width <= 0.0 || height <= 0.0 {
        return Err(Error::Refused("the field has no visible size"));
    }
    let look = dictionary(document, widget, b"MK", budget);
    let turn = look
        .and_then(|look| look.get(b"R").ok())
        .and_then(|turn| budget.resolve(document, turn).ok()?.1.as_i64().ok())
        .unwrap_or(0)
        .rem_euclid(360);
    let (size, matrix) = match turn {
        90 => ([height, width], [0., 1., -1., 0., width, 0.]),
        180 => ([width, height], [-1., 0., 0., -1., width, height]),
        270 => ([height, width], [0., -1., 1., 0., 0., height]),
        _ => ([width, height], [1., 0., 0., 1., 0., 0.]),
    };
    let mut paint = |key: &[u8], line| color(document, look?.get(key).ok()?, line, budget);
    let (fill, line) = (paint(b"BG", false), paint(b"BC", true));
    let style = dictionary(document, widget, b"BS", budget);
    let border = if let Some(style) = style {
        let border = style.get(b"W").ok();
        border.map_or(Ok(1.0), |border| {
            number(budget.resolve(document, border)?.1)
        })
    } else if let Ok(values) = widget.get(b"Border") {
        let values = budget.resolve(document, values)?.1.as_array()?;
        values.get(2).map_or(Ok(1.0), |border| {
            number(budget.resolve(document, border)?.1)
        })
    } else {
        Ok(1.0)
    };
    let border = border.unwrap_or(1.0).clamp(0.0, width.min(height) / 4.0);
    Ok(Frame {
        size,
        matrix,
        fill,
        border: if line.is_some() { border } else { 0.0 },
        line,
        underlined: style
            .and_then(|style| style.get(b"S").ok()?.as_name().ok())
            .is_some_and(|name| name == b"U"),
        round: false,
    })
}

impl Frame {
    fn rectangle(&self, inset: f64) -> Vec<Operation> {
        let [width, height] = self.size;
        if self.round {
            return circle(
                [width / 2.0, height / 2.0],
                (width.min(height) / 2.0 - inset).max(0.1),
            );
        }
        vec![operation(
            "re",
            [inset, inset, width - 2.0 * inset, height - 2.0 * inset].map(real),
        )]
    }

    /// Background and border. `cells` is the number of boxes of a comb field.
    fn paint(&self, cells: Option<usize>) -> Vec<Operation> {
        let mut output = Vec::new();
        if let Some(fill) = &self.fill {
            output.extend([operation("q", []), fill.clone()]);
            output.extend(self.rectangle(0.0));
            output.extend([operation("f", []), operation("Q", [])]);
        }
        if let Some(line) = self.line.as_ref().filter(|_| self.border > 0.0) {
            let [width, height] = self.size;
            let half = self.border / 2.0;
            output.extend([
                operation("q", []),
                line.clone(),
                operation("w", [real(self.border)]),
            ]);
            if self.underlined {
                output.push(operation("m", [real(0.0), real(half)]));
                output.push(operation("l", [real(width), real(half)]));
            } else {
                output.extend(self.rectangle(half));
            }
            for cell in 1..cells.unwrap_or(1) {
                let x = width * cell as f64 / cells.unwrap_or(1) as f64;
                output.push(operation("m", [real(x), real(0.0)]));
                output.push(operation("l", [real(x), real(height)]));
            }
            output.extend([operation("S", []), operation("Q", [])]);
        }
        output
    }

    fn form(&self) -> Dictionary {
        let [width, height] = self.size;
        dictionary! {
            "Type" => "XObject", "Subtype" => "Form",
            "BBox" => vec![real(0.0), real(0.0), real(width), real(height)],
            "Matrix" => self.matrix.map(real).to_vec(),
        }
    }
}

fn circle([x, y]: [f64; 2], radius: f64) -> Vec<Operation> {
    // Four curves; this factor makes them round.
    let bend = radius * 0.5523;
    let curve = |points: [f64; 6]| operation("c", points.map(real));
    vec![
        operation("m", [real(x + radius), real(y)]),
        curve([x + radius, y + bend, x + bend, y + radius, x, y + radius]),
        curve([x - bend, y + radius, x - radius, y + bend, x - radius, y]),
        curve([x - radius, y - bend, x - bend, y - radius, x, y - radius]),
        curve([x + bend, y - radius, x + radius, y - bend, x + radius, y]),
        operation("h", []),
    ]
}

/// Number of boxes of a comb field, or nothing for other fields.
pub(super) fn cells(
    pdf: &PdfDocument,
    field: ObjectId,
    flags: u32,
    budget: &mut Budget,
) -> Result<Option<usize>> {
    // Comb counts only without the multiline, password and file flags.
    if flags & (1 << 24) == 0 || flags & (1 << 12 | 1 << 13 | 1 << 20) != 0 {
        return Ok(None);
    }
    let count = inherited(&pdf.document, field, b"MaxLen", budget)?
        .and_then(|count| count.as_i64().ok())
        .and_then(|count| usize::try_from(count).ok());
    Ok(count.filter(|count| (1..=1000).contains(count)))
}

pub(super) fn plan(
    pdf: &PdfDocument,
    widget: ObjectId,
    field: ObjectId,
    value: &str,
    line: Line,
    budget: &mut Budget,
) -> Result<WidgetPlan> {
    let document = &pdf.document;
    let dict = document.get_dictionary(widget)?;
    let frame = frame(document, dict, budget)?;
    let flags = inherited(document, field, b"Ff", budget)?
        .and_then(|flags| flags.as_i64().ok())
        .and_then(|flags| u32::try_from(flags).ok())
        .unwrap_or(0);
    let cells = cells(pdf, field, flags, budget)?;
    let catalog = document.catalog()?;
    let form = budget
        .resolve(document, catalog.get(b"AcroForm")?)?
        .1
        .as_dict()?;
    let look = inherited(document, field, b"DA", budget)?.or(form
        .get(b"DA")
        .ok()
        .and_then(|look| Some(budget.resolve(document, look).ok()?.1)));
    let align = inherited(document, field, b"Q", budget)?
        .or(form.get(b"Q").ok())
        .and_then(|align| align.as_i64().ok())
        .filter(|align| (0..=2).contains(align))
        .unwrap_or(0);
    let [width, height] = frame.size;
    let mut content = frame.paint(cells);
    content.push(operation("BMC", [Object::Name(b"Tx".to_vec())]));
    let place = content.len();
    content.extend([operation("n", []), operation("EMC", [])]);
    // Small fields keep most of their height for the text.
    let padding = (frame.border + 2.0).min(width.min(height) * 0.12);
    Ok(WidgetPlan {
        field,
        widget,
        base: frame.form(),
        fresh: true,
        content: Content {
            operations: content,
        },
        text_start: place,
        text_end: place,
        resources: Dictionary::new(),
        width,
        height,
        padding,
        q: align,
        style: lenient_style(look.and_then(|look| look.as_str().ok()).unwrap_or_default()),
        line,
        value: value.to_owned(),
        placed: None,
    })
}

/// One letter in the middle of each box.
pub(super) fn comb(
    font: &mut FontPlan<'_>,
    value: &str,
    plan: &WidgetPlan,
    cells: usize,
) -> Result<Layout> {
    let letters = value.graphemes(true).collect::<Vec<_>>();
    if letters.len() > cells {
        return Err(Error::Refused("text exceeds the field's character limit"));
    }
    let lines = letters
        .iter()
        .map(|letter| font.shape(letter))
        .collect::<Result<Vec<_>>>()?;
    let cell = plan.width / cells as f64;
    let widest = lines
        .iter()
        .map(|line| line.bounds[2] - line.bounds[0])
        .fold(0.05, f64::max);
    let inner = plan.height - 2.0 * plan.padding;
    let wanted = if plan.style.size > 0.0 {
        plan.style.size
    } else {
        inner / 1.15
    };
    let size = wanted.min(inner / 0.95).min(cell * 0.95 / widest);
    if !size.is_finite() || size < 1.0 {
        return Err(Error::Refused(
            "text does not fit in the boxes of the field",
        ));
    }
    let first = match plan.q {
        1 => (cells - lines.len()) / 2,
        2 => cells - lines.len(),
        _ => 0,
    };
    let base = (plan.height - size) / 2.0 + size * 0.25;
    // Places count from the top left corner inside the padding, in text sizes.
    let y = (base - (plan.height - plan.padding)) / size;
    let mut glyphs: Vec<Glyph> = Vec::new();
    for (index, line) in lines.into_iter().enumerate() {
        let middle = (first + index) as f64 * cell + cell / 2.0;
        let x = (middle - plan.padding) / size - (line.bounds[0] + line.bounds[2]) / 2.0;
        glyphs.extend(line.glyphs.into_iter().map(|mut glyph| {
            glyph.x += x;
            glyph.y += y;
            glyph
        }));
    }
    Ok(Layout {
        glyphs,
        size,
        runs: vec![],
    })
}

/// Pictures for a check box or radio button that has none: unchecked and checked.
pub(super) fn button(
    document: &Document,
    widget: &Dictionary,
    radio: bool,
    budget: &mut Budget,
) -> Result<[Stream; 2]> {
    let mut frame = frame(document, widget, budget)?;
    frame.round = radio;
    let [width, height] = frame.size;
    let off = frame.paint(None);
    let mut on = off.clone();
    let side = width.min(height) - 2.0 * frame.border;
    let (left, bottom) = ((width - side) / 2.0, (height - side) / 2.0);
    let at = |x: f64, y: f64| [real(left + x * side), real(bottom + y * side)];
    on.push(operation("q", []));
    if radio {
        on.push(operation("g", [real(0.0)]));
        on.extend(circle([width / 2.0, height / 2.0], side * 0.25));
        on.push(operation("f", []));
    } else {
        on.extend([
            operation("G", [real(0.0)]),
            operation("w", [real(side * 0.12)]),
            operation("J", [1.into()]),
            operation("j", [1.into()]),
            operation("m", at(0.22, 0.52)),
            operation("l", at(0.42, 0.28)),
            operation("l", at(0.78, 0.76)),
            operation("S", []),
        ]);
    }
    on.push(operation("Q", []));
    let stream = |operations| -> Result<Stream> {
        let mut form = frame.form();
        form.set("Resources", Dictionary::new());
        Ok(Stream::new(form, Content { operations }.encode()?))
    };
    Ok([stream(off)?, stream(on)?])
}
