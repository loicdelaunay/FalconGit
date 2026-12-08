//! Parsing of conflict markers for the merge tool.

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Segment {
    Common(Vec<String>),
    Conflict { ours: Vec<String>, base: Vec<String>, theirs: Vec<String>, ours_label: String, theirs_label: String },
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum Choice {
    #[default]
    Unresolved,
    Ours,
    Theirs,
    OursThenTheirs,
    TheirsThenOurs,
    Base,
    /// Some lines of each side (kept in file order), one side before the other.
    Lines { ours: Vec<bool>, theirs: Vec<bool>, theirs_first: bool },
}

impl Choice {
    /// Selected lines of each side, and whether the theirs side comes first.
    pub fn masks(&self, n_ours: usize, n_theirs: usize) -> (Vec<bool>, Vec<bool>, bool) {
        let all = |n: usize, v: bool| vec![v; n];
        match self {
            Choice::Ours => (all(n_ours, true), all(n_theirs, false), false),
            Choice::Theirs => (all(n_ours, false), all(n_theirs, true), true),
            Choice::OursThenTheirs => (all(n_ours, true), all(n_theirs, true), false),
            Choice::TheirsThenOurs => (all(n_ours, true), all(n_theirs, true), true),
            Choice::Lines { ours, theirs, theirs_first } => {
                let mut o = ours.clone();
                let mut t = theirs.clone();
                o.resize(n_ours, false);
                t.resize(n_theirs, false);
                (o, t, *theirs_first)
            }
            Choice::Unresolved | Choice::Base => (all(n_ours, false), all(n_theirs, false), false),
        }
    }

    /// The simplest choice for a line selection.
    pub fn from_masks(ours: Vec<bool>, theirs: Vec<bool>, theirs_first: bool) -> Choice {
        let (any_o, all_o) = (ours.iter().any(|b| *b), ours.iter().all(|b| *b));
        let (any_t, all_t) = (theirs.iter().any(|b| *b), theirs.iter().all(|b| *b));
        match (any_o, any_t) {
            (false, false) => Choice::Unresolved,
            (true, false) if all_o => Choice::Ours,
            (false, true) if all_t => Choice::Theirs,
            (true, true) if all_o && all_t => {
                if theirs_first {
                    Choice::TheirsThenOurs
                } else {
                    Choice::OursThenTheirs
                }
            }
            _ => Choice::Lines { ours, theirs, theirs_first },
        }
    }

    /// Is any line (or the whole, possibly empty, side) of this side in the output?
    pub fn has_side(&self, ours_side: bool) -> bool {
        match self {
            Choice::Ours => ours_side,
            Choice::Theirs => !ours_side,
            Choice::OursThenTheirs | Choice::TheirsThenOurs => true,
            Choice::Lines { ours, theirs, .. } => (if ours_side { ours } else { theirs }).iter().any(|b| *b),
            Choice::Unresolved | Choice::Base => false,
        }
    }

    /// Is the whole side in the output?
    pub fn has_whole_side(&self, ours_side: bool) -> bool {
        match self {
            Choice::Lines { ours, theirs, .. } => {
                let v = if ours_side { ours } else { theirs };
                !v.is_empty() && v.iter().all(|b| *b)
            }
            c => c.has_side(ours_side),
        }
    }

    /// Adds or removes a whole side (clicking a side's checkbox).
    pub fn toggle_side(&self, ours_side: bool, n_ours: usize, n_theirs: usize) -> Choice {
        let had = self.has_whole_side(ours_side);
        let has_other = self.has_side(!ours_side);
        if let Choice::Lines { .. } = self {
            let (mut o, mut t, tf) = self.masks(n_ours, n_theirs);
            let side = if ours_side { &mut o } else { &mut t };
            side.iter_mut().for_each(|b| *b = !had);
            let c = Choice::from_masks(o, t, tf);
            // an empty side cannot be expressed with masks
            return if c == Choice::Unresolved && !had { if ours_side { Choice::Ours } else { Choice::Theirs } } else { c };
        }
        match (had, has_other) {
            (true, true) => {
                // keep the other side only
                if ours_side {
                    Choice::Theirs
                } else {
                    Choice::Ours
                }
            }
            (true, false) => Choice::Unresolved,
            (false, true) => {
                // the side already chosen stays first
                if ours_side {
                    Choice::TheirsThenOurs
                } else {
                    Choice::OursThenTheirs
                }
            }
            (false, false) => {
                if ours_side {
                    Choice::Ours
                } else {
                    Choice::Theirs
                }
            }
        }
    }

    /// Adds or removes one line of a side (clicking a line's checkbox).
    pub fn toggle_line(&self, ours_side: bool, line: usize, n_ours: usize, n_theirs: usize) -> Choice {
        let had_o = self.has_side(true);
        let had_t = self.has_side(false);
        let (mut o, mut t, mut tf) = self.masks(n_ours, n_theirs);
        {
            let side = if ours_side { &mut o } else { &mut t };
            if let Some(b) = side.get_mut(line) {
                *b = !*b;
            }
        }
        // the side picked first goes first
        if !had_o && !had_t {
            tf = !ours_side;
        } else if ours_side && !had_o {
            tf = true;
        } else if !ours_side && !had_t {
            tf = false;
        }
        Choice::from_masks(o, t, tf)
    }
}

pub fn parse(text: &str) -> Vec<Segment> {
    let mut out = Vec::new();
    let mut common = Vec::new();
    let mut lines = text.split_inclusive('\n').peekable();
    while let Some(line) = lines.next() {
        let l = line.trim_end_matches(['\n', '\r']);
        if l.starts_with("<<<<<<<") {
            if !common.is_empty() {
                out.push(Segment::Common(std::mem::take(&mut common)));
            }
            let ours_label = l.trim_start_matches('<').trim().to_string();
            let mut ours = Vec::new();
            let mut base = Vec::new();
            let mut theirs = Vec::new();
            let mut theirs_label = String::new();
            let mut stage = 0; // 0 ours, 1 base, 2 theirs
            for line in lines.by_ref() {
                let t = line.trim_end_matches(['\n', '\r']);
                if t.starts_with("|||||||") && stage == 0 {
                    stage = 1;
                } else if t.starts_with("=======") && stage < 2 {
                    stage = 2;
                } else if t.starts_with(">>>>>>>") && stage == 2 {
                    theirs_label = t.trim_start_matches('>').trim().to_string();
                    break;
                } else {
                    match stage {
                        0 => ours.push(line.to_string()),
                        1 => base.push(line.to_string()),
                        _ => theirs.push(line.to_string()),
                    }
                }
            }
            out.push(Segment::Conflict { ours, base, theirs, ours_label, theirs_label });
        } else {
            common.push(line.to_string());
        }
    }
    if !common.is_empty() {
        out.push(Segment::Common(common));
    }
    out
}

pub fn has_markers(text: &str) -> bool {
    text.lines().any(|l| l.starts_with("<<<<<<<")) && text.lines().any(|l| l.starts_with(">>>>>>>"))
}

/// Where a line of the merge output comes from (used to colour the output panel).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    Common,
    Ours,
    Theirs,
    Base,
    Marker,
    /// typed by hand in the output
    Edited,
}

/// Text and per-line origins produced by one conflict for a given choice.
fn piece(seg: &Segment, choice: Choice, out: &mut String, origins: &mut Vec<Origin>) {
    let push = |out: &mut String, origins: &mut Vec<Origin>, v: &Vec<String>, o: Origin| {
        for l in v {
            out.push_str(l);
            origins.push(o);
        }
    };
    match seg {
        Segment::Common(lines) => push(out, origins, lines, Origin::Common),
        Segment::Conflict { ours, base, theirs, ours_label, theirs_label } => match choice {
            Choice::Lines { ours: om, theirs: tm, theirs_first } => {
                let pick = |out: &mut String, origins: &mut Vec<Origin>, v: &Vec<String>, m: &Vec<bool>, o: Origin| {
                    for (l, _) in v.iter().zip(m.iter().chain(std::iter::repeat(&false))).filter(|(_, b)| **b) {
                        out.push_str(l);
                        origins.push(o);
                    }
                };
                if theirs_first {
                    pick(out, origins, theirs, &tm, Origin::Theirs);
                    pick(out, origins, ours, &om, Origin::Ours);
                } else {
                    pick(out, origins, ours, &om, Origin::Ours);
                    pick(out, origins, theirs, &tm, Origin::Theirs);
                }
            }
            Choice::Ours => push(out, origins, ours, Origin::Ours),
            Choice::Theirs => push(out, origins, theirs, Origin::Theirs),
            Choice::Base => push(out, origins, base, Origin::Base),
            Choice::OursThenTheirs => {
                push(out, origins, ours, Origin::Ours);
                push(out, origins, theirs, Origin::Theirs);
            }
            Choice::TheirsThenOurs => {
                push(out, origins, theirs, Origin::Theirs);
                push(out, origins, ours, Origin::Ours);
            }
            Choice::Unresolved => {
                out.push_str(&format!("<<<<<<< {ours_label}\n"));
                origins.push(Origin::Marker);
                push(out, origins, ours, Origin::Ours);
                out.push_str("=======\n");
                origins.push(Origin::Marker);
                push(out, origins, theirs, Origin::Theirs);
                out.push_str(&format!(">>>>>>> {theirs_label}\n"));
                origins.push(Origin::Marker);
            }
        },
    }
}

/// Line (0-based) where each conflict starts in the rendered output.
pub fn conflict_lines(segments: &[Segment], choices: &[Choice]) -> Vec<(usize, usize)> {
    let mut line = 0;
    let mut ci = 0;
    let mut out = Vec::new();
    for s in segments {
        match s {
            Segment::Common(l) => line += l.len(),
            Segment::Conflict { .. } => {
                let n = render_piece(s, choices.get(ci).cloned().unwrap_or_default()).split_inclusive('\n').count();
                out.push((line, n));
                line += n;
                ci += 1;
            }
        }
    }
    out
}

/// Text of one conflict for a given choice.
pub fn render_piece(seg: &Segment, choice: Choice) -> String {
    let mut out = String::new();
    piece(seg, choice, &mut out, &mut Vec::new());
    out
}

/// Builds the output text from the segments and per-conflict choices.
pub fn render(segments: &[Segment], choices: &[Choice]) -> String {
    render_with_origins(segments, choices).0
}

/// Like [`render`], also returning where each output line comes from.
pub fn render_with_origins(segments: &[Segment], choices: &[Choice]) -> (String, Vec<Origin>) {
    let mut out = String::new();
    let mut origins = Vec::new();
    let mut ci = 0;
    for s in segments {
        let c = if matches!(s, Segment::Conflict { .. }) {
            ci += 1;
            choices.get(ci - 1).cloned().unwrap_or_default()
        } else {
            Choice::Unresolved
        };
        piece(s, c, &mut out, &mut origins);
    }
    (out, origins)
}

/// Origins of the lines of an output edited by hand: lines identical to the
/// pristine rendering keep their origin, the others are marked [`Origin::Edited`].
pub fn origins_of(output: &str, segments: &[Segment], choices: &[Choice]) -> Vec<Origin> {
    use similar::{capture_diff_slices, Algorithm, DiffOp};
    let (pristine, porig) = render_with_origins(segments, choices);
    let a: Vec<&str> = pristine.split_inclusive('\n').map(|l| l.trim_end_matches(['\n', '\r'])).collect();
    let b: Vec<&str> = output.split_inclusive('\n').map(|l| l.trim_end_matches(['\n', '\r'])).collect();
    if a == b {
        return porig;
    }
    let mut out = vec![Origin::Edited; b.len()];
    for op in capture_diff_slices(Algorithm::Myers, &a, &b) {
        if let DiffOp::Equal { old_index, new_index, len } = op {
            for k in 0..len {
                out[new_index + k] = porig.get(old_index + k).copied().unwrap_or(Origin::Common);
            }
        }
    }
    out
}

/// Applies a new choice for conflict `idx` to an output that may have been edited by
/// hand: only the text of that conflict is replaced, the rest of the edits are kept.
/// Returns None when the conflict's current text can no longer be found.
pub fn apply_choice(output: &str, segments: &[Segment], choices: &[Choice], idx: usize, new: Choice) -> Option<String> {
    let mut expected = 0usize;
    let mut anchor: Option<&str> = None;
    let mut ci = 0;
    let mut target = None;
    for s in segments {
        match s {
            Segment::Common(lines) => {
                expected += lines.iter().map(|l| l.len()).sum::<usize>();
                anchor = lines.last().map(|l| l.as_str());
            }
            Segment::Conflict { .. } => {
                let c = choices.get(ci).cloned().unwrap_or_default();
                if ci == idx {
                    target = Some((s, c));
                    break;
                }
                expected += render_piece(s, c).len();
                anchor = None;
                ci += 1;
            }
        }
    }
    let (seg, old) = target?;
    let old_piece = render_piece(seg, old);
    let new_piece = render_piece(seg, new);
    let closest = |needle: &str| -> Option<usize> {
        let mut best: Option<usize> = None;
        let mut from = 0;
        while let Some(p) = output[from..].find(needle) {
            let at = from + p;
            if best.map(|b| at.abs_diff(expected) < b.abs_diff(expected)).unwrap_or(true) {
                best = Some(at);
            }
            from = at + needle.len().max(1);
            if from > output.len() {
                break;
            }
        }
        best
    };
    let at = if !old_piece.is_empty() {
        closest(&old_piece)?
    } else if let Some(a) = anchor.filter(|a| !a.trim().is_empty()) {
        // nothing chosen yet for this conflict: insert right after the preceding common line
        closest(a).map(|p| p + a.len())?
    } else {
        // snap the expected offset to a line start
        let mut e = expected.min(output.len());
        while !output.is_char_boundary(e) {
            e -= 1;
        }
        output[..e].rfind('\n').map(|p| p + 1).unwrap_or(0)
    };
    let mut out = String::with_capacity(output.len() + new_piece.len());
    out.push_str(&output[..at]);
    out.push_str(&new_piece);
    out.push_str(&output[at + old_piece.len()..]);
    Some(out)
}

/// Builds segments from the three sides when the working file has no markers
/// (computed with a line based 3-way merge).
pub fn from_sides(base: &str, ours: &str, theirs: &str) -> Vec<Segment> {
    use similar::{capture_diff_slices, Algorithm, DiffOp};
    let b: Vec<&str> = base.split_inclusive('\n').collect();
    let o: Vec<&str> = ours.split_inclusive('\n').collect();
    let t: Vec<&str> = theirs.split_inclusive('\n').collect();
    // map base line -> matched index in ours/theirs
    let map = |other: &[&str]| -> Vec<Option<usize>> {
        let mut m = vec![None; b.len()];
        for op in capture_diff_slices(Algorithm::Myers, &b, other) {
            if let DiffOp::Equal { old_index, new_index, len } = op {
                for k in 0..len {
                    m[old_index + k] = Some(new_index + k);
                }
            }
        }
        m
    };
    let mo = map(&o);
    let mt = map(&t);
    let mut out: Vec<Segment> = Vec::new();
    let (mut bi, mut oi, mut ti) = (0usize, 0usize, 0usize);
    let push_common = |out: &mut Vec<Segment>, l: &str| match out.last_mut() {
        Some(Segment::Common(v)) => v.push(l.to_string()),
        _ => out.push(Segment::Common(vec![l.to_string()])),
    };
    loop {
        // stable line: base line matched in both at the current positions
        if bi < b.len() && mo[bi] == Some(oi) && mt[bi] == Some(ti) {
            push_common(&mut out, b[bi]);
            bi += 1;
            oi += 1;
            ti += 1;
            continue;
        }
        if bi >= b.len() && oi >= o.len() && ti >= t.len() {
            break;
        }
        // find next sync point
        let mut nb = bi;
        while nb < b.len() && !(mo[nb].map(|x| x >= oi).unwrap_or(false) && mt[nb].map(|x| x >= ti).unwrap_or(false)) {
            nb += 1;
        }
        let (no, nt) = if nb < b.len() { (mo[nb].unwrap(), mt[nb].unwrap()) } else { (o.len(), t.len()) };
        let base_chunk: Vec<String> = b[bi..nb].iter().map(|s| s.to_string()).collect();
        let ours_chunk: Vec<String> = o[oi..no].iter().map(|s| s.to_string()).collect();
        let theirs_chunk: Vec<String> = t[ti..nt].iter().map(|s| s.to_string()).collect();
        if ours_chunk == base_chunk {
            theirs_chunk.iter().for_each(|l| push_common(&mut out, l));
        } else if theirs_chunk == base_chunk || ours_chunk == theirs_chunk {
            ours_chunk.iter().for_each(|l| push_common(&mut out, l));
        } else {
            out.push(Segment::Conflict {
                ours: ours_chunk,
                base: base_chunk,
                theirs: theirs_chunk,
                ours_label: "ours".into(),
                theirs_label: "theirs".into(),
            });
        }
        bi = nb;
        oi = no;
        ti = nt;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parse_and_render() {
        let t = "a\n<<<<<<< HEAD\nb\n=======\nc\n>>>>>>> feat\nd\n";
        let s = parse(t);
        assert_eq!(s.len(), 3);
        assert_eq!(render(&s, &[Choice::Theirs]), "a\nc\nd\n");
        assert_eq!(render(&s, &[Choice::Unresolved]), t);
    }
    #[test]
    fn choice_keeps_manual_edits() {
        let t = "top\n<<<<<<< HEAD\nb\n=======\nc\n>>>>>>> feat\nmid\n<<<<<<< HEAD\nx\n=======\ny\n>>>>>>> feat\nend\n";
        let s = parse(t);
        let mut ch = vec![Choice::Unresolved; 2];
        // hand edit at the top, then pick B for the first conflict and A for the second
        let edited = t.replace("top\n", "top edited\n");
        let o = apply_choice(&edited, &s, &ch, 0, Choice::Theirs).unwrap();
        ch[0] = Choice::Theirs;
        assert_eq!(o, "top edited\nc\nmid\n<<<<<<< HEAD\nx\n=======\ny\n>>>>>>> feat\nend\n");
        let o = apply_choice(&o, &s, &ch, 1, Choice::OursThenTheirs).unwrap();
        ch[1] = Choice::OursThenTheirs;
        assert_eq!(o, "top edited\nc\nmid\nx\ny\nend\n");
        let org = origins_of(&o, &s, &ch);
        assert_eq!(org, vec![Origin::Edited, Origin::Theirs, Origin::Common, Origin::Ours, Origin::Theirs, Origin::Common]);
        // switching back to "A" replaces only that block
        let o = apply_choice(&o, &s, &ch, 0, Choice::Ours).unwrap();
        assert_eq!(o, "top edited\nb\nmid\nx\ny\nend\n");
    }
    #[test]
    fn line_selection() {
        let t = "a\n<<<<<<< HEAD\no1\no2\n=======\nt1\nt2\n>>>>>>> feat\nz\n";
        let s = parse(t);
        // pick t2 first, then o1: theirs first
        let c = Choice::Unresolved.toggle_line(false, 1, 2, 2);
        assert_eq!(render(&s, &[c.clone()]), "a\nt2\nz\n");
        let c = c.toggle_line(true, 0, 2, 2);
        assert_eq!(render(&s, &[c.clone()]), "a\nt2\no1\nz\n");
        let (_, o) = render_with_origins(&s, &[c.clone()]);
        assert_eq!(o, vec![Origin::Common, Origin::Theirs, Origin::Ours, Origin::Common]);
        // whole sides normalise back to the simple choices
        let c = c.toggle_line(true, 1, 2, 2).toggle_line(false, 0, 2, 2);
        assert_eq!(c, Choice::TheirsThenOurs);
        assert_eq!(c.toggle_side(false, 2, 2), Choice::Ours);
        assert_eq!(Choice::Ours.toggle_side(false, 2, 2), Choice::OursThenTheirs);
        assert_eq!(Choice::Ours.toggle_side(true, 2, 2), Choice::Unresolved);
        assert_eq!(Choice::Ours.toggle_line(true, 0, 2, 2), Choice::Lines { ours: vec![false, true], theirs: vec![false, false], theirs_first: false });
        // empty side
        assert_eq!(Choice::Unresolved.toggle_side(true, 0, 2), Choice::Ours);
        assert_eq!(conflict_lines(&s, &[Choice::Unresolved]), vec![(1, 7)]);
        assert_eq!(conflict_lines(&s, &[Choice::Theirs]), vec![(1, 2)]);
    }
    #[test]
    fn three_way() {
        let s = from_sides("a\nb\nc\nd\ne\n", "a\nB\nc\nd\ne\n", "a\nb\nc\nd\nE\n");
        assert_eq!(render(&s, &[]), "a\nB\nc\nd\nE\n");
        let s = from_sides("a\nb\nc\n", "a\nX\nc\n", "a\nY\nc\n");
        assert!(s.iter().any(|x| matches!(x, Segment::Conflict { .. })));
    }
}
