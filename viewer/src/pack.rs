// Milestone 24: how the model's data travels from stageflow to the viewer.
//
// A large project repeats itself: thousands of panels share a type, a level and a
// status, and every one names the same thirty columns. So each different text is sent
// once, in `words`, and everything else points to it by number. (Power BI's VertiPaq
// engine does the same to a column and calls it dictionary encoding.) An upright box is
// sent as its two end corners instead of all eight.
//
// Both sides use this one file, stageflow to pack and the viewer to unpack, so they
// can't disagree about the order of the numbers.

use std::collections::HashMap;
use std::rc::Rc;

use serde::{Deserialize, Serialize};

use crate::math::V3;
use crate::scene::{cuboid, Data, El};

/// The page's data, packed.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Page {
    /// Every different text, once.
    pub words: Vec<String>,
    /// Every different list of columns, once (most elements have the same ones).
    pub columns: Vec<Vec<u32>>,
    /// For each element: ID, name, building, storey, group, stage, which list of
    /// columns, and then a value for each of those columns.
    pub els: Vec<Vec<u32>>,
    /// For each element, its boxes: 6 numbers (lowest and highest corner), or 24 for a
    /// box that is turned; and one number more when the box is glass.
    pub boxes: Vec<Vec<Vec<f32>>>,
    pub select: Option<String>,
    pub inset: f32,
    pub colour_by: Option<String>,
    pub stages: Vec<(String, String)>,
}

/// One element, as stageflow has it.
pub struct Part<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub building: &'a str,
    pub storey: &'a str,
    pub group: u8,
    pub stage: &'a str,
    pub boxes: &'a [[[f64; 3]; 8]],
    pub glass: &'a [bool],
}

#[derive(Default)]
pub struct Packer {
    page: Page,
    words: HashMap<String, u32>,
    columns: HashMap<Vec<u32>, u32>,
}

/// To a tenth of a millimetre: finer than any model is built, and short to write.
fn tidy(v: f64) -> f32 {
    ((v * 1e4).round() / 1e4) as f32
}

impl Packer {
    fn word(&mut self, w: &str) -> u32 {
        if let Some(n) = self.words.get(w) {
            return *n;
        }
        let n = self.page.words.len() as u32;
        self.page.words.push(w.to_string());
        self.words.insert(w.to_string(), n);
        n
    }

    pub fn add<'a>(&mut self, p: &Part, props: impl IntoIterator<Item = (&'a str, &'a str)>) {
        let (names, values): (Vec<u32>, Vec<u32>) = props.into_iter().map(|(k, v)| (self.word(k), self.word(v))).unzip();
        let next = self.page.columns.len() as u32;
        let set = *self.columns.entry(names).or_insert_with_key(|k| {
            self.page.columns.push(k.clone());
            next
        });
        let mut e = vec![self.word(p.id), self.word(p.name), self.word(p.building), self.word(p.storey), p.group as u32, self.word(p.stage), set];
        e.extend(values);
        self.page.els.push(e);
        let boxes = p.boxes.iter().enumerate().map(|(i, b)| {
            let b = b.map(|c| c.map(tidy));
            let mut n = if cuboid(b[0], b[6]) == b { [b[0], b[6]].concat() } else { b.concat() };
            if p.glass.get(i) == Some(&true) {
                n.push(1.0);
            }
            n
        });
        self.page.boxes.push(boxes.collect());
    }

    /// The whole page; what is not the elements comes from `rest`.
    pub fn finish(self, rest: Page) -> Page {
        Page { words: self.page.words, columns: self.page.columns, els: self.page.els, boxes: self.page.boxes, ..rest }
    }
}

/// One day of the timeline: every element's group and stage, in the page's order. There
/// are only a few different ones, so each is sent once and the elements point to it.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Frame {
    pub kinds: Vec<(u8, String)>,
    pub of: Vec<usize>,
}

impl Frame {
    pub fn pack(states: Vec<(u8, String)>) -> Frame {
        let mut f = Frame::default();
        for s in states {
            let at = f.kinds.iter().position(|k| *k == s).unwrap_or_else(|| {
                f.kinds.push(s);
                f.kinds.len() - 1
            });
            f.of.push(at);
        }
        f
    }

    pub fn unpack(self) -> Result<Vec<(u8, String)>, String> {
        self.of.iter().map(|&i| self.kinds.get(i).cloned().ok_or_else(|| "a stage is missing from the day's data".to_string())).collect()
    }
}

/// The address of an item's page; stageflow reads it back with the usual %XX rule.
fn item_page(id: &str) -> String {
    let mut s = String::from("/item?id=");
    for b in id.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => s.push(b as char),
            _ => s += &format!("%{b:02X}"),
        }
    }
    s
}

impl TryFrom<Page> for Data {
    type Error = String;

    fn try_from(p: Page) -> Result<Data, String> {
        if p.boxes.len() != p.els.len() {
            return Err(format!("{} elements but {} shapes", p.els.len(), p.boxes.len()));
        }
        // one copy of each text, shared by all the elements that have it
        let words: Vec<Rc<str>> = p.words.into_iter().map(Rc::from).collect();
        let word = |n: u32| words.get(n as usize).cloned().ok_or("a text is missing from the page's data");
        let elements = p.els.iter().zip(p.boxes).map(|(e, shape)| {
            let [id, name, building, storey, group, stage, set, values @ ..] = e.as_slice() else { return Err("an element of the page's data is cut short".to_string()) };
            let columns = p.columns.get(*set as usize).filter(|c| c.len() == values.len()).ok_or("an element's columns and values don't match")?;
            let id = word(*id)?.to_string();
            let mut boxes = Vec::with_capacity(shape.len());
            let mut glass = Vec::with_capacity(shape.len());
            for n in &shape {
                let corner = |i: usize| -> V3 { [n[i * 3], n[i * 3 + 1], n[i * 3 + 2]] };
                boxes.push(match n.len() {
                    6 | 7 => cuboid(corner(0), corner(1)),
                    24 | 25 => std::array::from_fn(corner),
                    k => return Err(format!("a box can't have {k} numbers")),
                });
                glass.push(n.len() % 2 == 1);
            }
            Ok(El {
                href: (!id.is_empty()).then(|| item_page(&id)),
                id,
                name: word(*name)?.to_string(),
                building: word(*building)?.to_string(),
                storey: word(*storey)?.to_string(),
                group: (*group).min(4) as u8,
                stage: word(*stage)?.to_string(),
                props: columns.iter().zip(values).map(|(k, v)| Ok((word(*k)?, word(*v)?))).collect::<Result<_, String>>()?,
                boxes,
                glass,
                tris: vec![],
                glass_from: 0,
                edges: vec![],
            })
        });
        Ok(Data { elements: elements.collect::<Result<_, String>>()?, select: p.select, inset: p.inset, colour_by: p.colour_by, stages: p.stages })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_comes_out_as_it_went_in() {
        let upright = cuboid([0.0; 3], [1.0, 0.2, 3.4]).map(|c| c.map(f64::from));
        let mut turned = upright;
        turned[1] = [0.8, 0.6, 0.00004]; // a corner of its own, and a hair above the ground
        let mut k = Packer::default();
        let shape = [upright, turned];
        let part = |id, glass| Part { id, name: "P-1", building: "Block A", storey: "", group: 2, stage: "Fitted", boxes: &shape, glass };
        k.add(&part("ż 1/2", &[false, true]), [("type", "Door"), ("block", "Block A")]);
        k.add(&part("", &[]), [("type", "Door")]);
        k.add(&part("3", &[]), [("type", "Window"), ("block", "Block A")]);
        let page = k.finish(Page { select: Some("3".into()), inset: 0.15, ..Default::default() });
        assert_eq!(page.words.iter().filter(|w| *w == "Block A").count(), 1, "a building and a value share the text");
        assert_eq!((page.columns.len(), page.boxes[0][0].len(), page.boxes[0][1].len()), (2, 6, 25));

        // through JSON, as in the page
        let d: Data = serde_json::from_str(&serde_json::to_string(&page).unwrap()).unwrap();
        let e = &d.elements[0];
        assert_eq!((e.id.as_str(), e.name.as_str(), e.building.as_str(), e.group, e.stage.as_str()), ("ż 1/2", "P-1", "Block A", 2, "Fitted"));
        assert_eq!(e.href.as_deref(), Some("/item?id=%C5%BC%201%2F2"));
        assert_eq!(e.props, [("type".into(), "Door".into()), ("block".into(), "Block A".into())]);
        assert_eq!((e.boxes[0], e.boxes[1][1], e.glass.as_slice()), (cuboid([0.0; 3], [1.0, 0.2, 3.4]), [0.8, 0.6, 0.0], &[false, true][..]));
        assert_eq!((d.elements[1].href.as_deref(), d.elements[1].props.len()), (None, 1), "no item, no page");
        assert_eq!((d.select.as_deref(), d.inset), (Some("3"), 0.15));
    }

    #[test]
    fn a_day_comes_out_as_it_went_in() {
        let day: Vec<(u8, String)> = [(2, "Fitted"), (0, "Not Started"), (2, "Fitted"), (3, "not in the filter")].map(|(g, s)| (g, s.into())).into();
        let f = Frame::pack(day.clone());
        assert_eq!((f.kinds.len(), f.of.as_slice()), (3, &[0, 1, 0, 2][..]));
        assert_eq!(f.unpack().unwrap(), day);
        assert!(Frame { kinds: vec![], of: vec![0] }.unpack().is_err());
    }

    #[test]
    fn a_damaged_page_says_so() {
        let page = |els: Vec<Vec<u32>>, shape: Vec<f32>| Page { words: vec!["a".into()], columns: vec![vec![0]], els, boxes: vec![vec![shape]], ..Default::default() };
        let ok = vec![0, 0, 0, 0, 1, 0, 0, 0];
        assert!(Data::try_from(page(vec![ok.clone()], vec![0.0; 6])).is_ok());
        for (els, shape) in [(vec![ok[..7].to_vec()], 6), (vec![ok[..3].to_vec()], 6), (vec![vec![9, 0, 0, 0, 1, 0, 0, 0]], 6), (vec![ok.clone()], 5), (vec![], 6)] {
            assert!(Data::try_from(page(els, vec![0.0; shape])).is_err());
        }
    }
}
