//! Tweaks: knobs Claude makes for a deck (a slider, a toggle or a choice), each bound to model
//! properties on one slide or across the deck, so one move changes every place it binds.
//!
//! A tweak lives in `deck.json` under `tweaks`. Each binding picks slides (none listed means every
//! slide), elements on them (by id, zone or type; none means the slide itself) and one property
//! from a short list the layout reads: the slide's `layout`, an element's `box.x`, `box.y`,
//! `box.w`, `box.h`, `build`, or its style `size`, `color`, `fill`, `line` and `align`. A slider
//! sets a number (`scale` and `offset` map it); a toggle and a choice set the value `values` gives
//! for the position, or the choice itself.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::model::{Body, Element, Slide};

/// The properties a binding can set.
pub const PROPS: &[&str] = &[
    "layout",
    "box.x",
    "box.y",
    "box.w",
    "box.h",
    "build",
    "style.size",
    "style.color",
    "style.fill",
    "style.line",
    "style.align",
];

/// The most bindings one tweak holds.
pub const MAX_BINDS: usize = 32;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tweak {
    pub id: String,
    /// A short label in sentence case, shown beside the control.
    pub label: String,
    pub control: Control,
    /// Where the control stands now.
    pub value: Value,
    pub binds: Vec<Bind>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Control {
    Slider {
        min: f64,
        max: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        step: Option<f64>,
        /// Shown after the number, such as `pt` or `in`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        unit: Option<String>,
    },
    Toggle,
    Choice {
        options: Vec<String>,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Bind {
    /// Slide ids; none means every slide of the deck.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub slides: Vec<String>,
    /// Element ids, matched inside groups too.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub elements: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zone: Option<String>,
    #[serde(default, rename = "type", skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    pub prop: String,
    /// A slider's number becomes `offset + scale × value`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset: Option<f64>,
    /// For a toggle (`on`, `off`) or a choice (by option): the value the property takes.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub values: BTreeMap<String, Value>,
}

impl Bind {
    fn on_slide_itself(&self) -> bool {
        self.elements.is_empty() && self.zone.is_none() && self.kind.is_none()
    }

    fn matches(&self, e: &Element) -> bool {
        (self.elements.is_empty() || self.elements.contains(&e.id))
            && self.zone.as_deref().is_none_or(|z| e.place.zone() == Some(z))
            && self.kind.as_deref().is_none_or(|k| e.body.kind() == k)
    }

    fn slide_ids<'a>(&'a self, order: &'a [String]) -> &'a [String] {
        if self.slides.is_empty() { order } else { &self.slides }
    }
}

/// What is wrong with a tweak, before it is stored. `order` is the deck's slide order.
pub fn check(t: &Tweak, order: &[String], slides: &BTreeMap<String, Slide>) -> Result<(), String> {
    if !crate::is_plain_id(&t.id) {
        return Err(format!("tweak id `{}` is not plain", t.id));
    }
    if t.label.trim().is_empty() {
        return Err("a tweak needs a label".into());
    }
    match &t.control {
        Control::Slider { min, max, step, .. } => {
            if !(min.is_finite() && max.is_finite() && min < max) {
                return Err("a slider needs a finite `min` below its `max`".into());
            }
            if step.is_some_and(|s| !(s.is_finite() && s > 0.0)) {
                return Err("a slider's `step` is a positive number".into());
            }
        }
        Control::Toggle => {}
        Control::Choice { options } => {
            if options.len() < 2 {
                return Err("a choice needs two options or more".into());
            }
            let mut sorted = options.clone();
            sorted.sort();
            sorted.dedup();
            if sorted.len() != options.len() {
                return Err("a choice lists each option once".into());
            }
        }
    }
    if t.binds.is_empty() || t.binds.len() > MAX_BINDS {
        return Err(format!("a tweak binds 1 to {MAX_BINDS} properties"));
    }
    for (i, b) in t.binds.iter().enumerate() {
        let n = i + 1;
        if !PROPS.contains(&b.prop.as_str()) {
            return Err(format!("binding {n}: `{}` is not one of {}", b.prop, PROPS.join(", ")));
        }
        if (b.prop == "layout") != b.on_slide_itself() {
            return Err(format!(
                "binding {n}: `layout` belongs to the slide, and every other property to elements"
            ));
        }
        if let Some(id) = b.slides.iter().find(|id| !slides.contains_key(*id)) {
            return Err(format!("binding {n}: there is no slide `{id}`"));
        }
        let mut found = false;
        for id in b.slide_ids(order) {
            let Some(slide) = slides.get(id) else { continue };
            found |= !readings(b, slide).is_empty();
        }
        if !found {
            let boxed = if b.prop.starts_with("box.") { " with a box of its own" } else { "" };
            return Err(format!("binding {n} matches nothing in the deck{boxed}"));
        }
        let numeric = matches!(t.control, Control::Slider { .. });
        if numeric && !b.values.is_empty() {
            return Err(format!(
                "binding {n}: a slider maps with `scale` and `offset`, not `values`"
            ));
        }
        if !numeric && (b.scale.is_some() || b.offset.is_some()) {
            return Err(format!("binding {n}: `scale` and `offset` are for sliders"));
        }
        if let Control::Toggle = t.control
            && !(b.values.contains_key("on") && b.values.contains_key("off"))
        {
            return Err(format!("binding {n}: a toggle gives `values` for `on` and `off`"));
        }
        if let Control::Choice { options } = &t.control
            && let Some(k) = b.values.keys().find(|k| !options.contains(k))
        {
            return Err(format!("binding {n}: `{k}` is not an option"));
        }
    }
    position(t, &t.value).map(|_| ())
}

/// The key a control's value maps through: `on`/`off`, the option, or none for a slider.
fn position(t: &Tweak, value: &Value) -> Result<Option<String>, String> {
    match &t.control {
        Control::Slider { min, max, .. } => match value.as_f64() {
            Some(v) if (*min..=*max).contains(&v) => Ok(None),
            _ => Err(format!("`{}` takes a number from {min} to {max}", t.label)),
        },
        Control::Toggle => match value.as_bool() {
            Some(on) => Ok(Some(if on { "on" } else { "off" }.to_string())),
            None => Err(format!("`{}` takes true or false", t.label)),
        },
        Control::Choice { options } => match value.as_str() {
            Some(o) if options.iter().any(|x| x == o) => Ok(Some(o.to_string())),
            _ => Err(format!("`{}` takes one of {}", t.label, options.join(", "))),
        },
    }
}

/// A number as a person would type it: a whole number without a fraction, so moving a knob back
/// gives back the very value the file held.
fn number(n: f64) -> Value {
    if n.fract() == 0.0 && n.abs() < 1e15 { json!(n as i64) } else { json!(n) }
}

/// The property value a binding sets for the control at `value`.
fn target(b: &Bind, key: Option<&str>, value: &Value) -> Result<Value, String> {
    match key {
        None => {
            let v = value.as_f64().unwrap_or(0.0);
            let out = b.offset.unwrap_or(0.0) + b.scale.unwrap_or(1.0) * v;
            // Keep sizes and positions readable in the files.
            let out = (out * 1000.0).round() / 1000.0;
            if !out.is_finite() {
                return Err(format!("`{}` would not be a finite number", b.prop));
            }
            Ok(number(out))
        }
        Some(k) => Ok(b.values.get(k).cloned().unwrap_or_else(|| json!(k))),
    }
}

/// The ids of the slides a tweak's bindings reach, in deck order.
pub fn reach(t: &Tweak, order: &[String]) -> Vec<String> {
    order
        .iter()
        .filter(|id| t.binds.iter().any(|b| b.slide_ids(order).contains(id)))
        .cloned()
        .collect()
}

/// The ids of the slides where a binding meets something it can set, in deck order.
pub fn touched(t: &Tweak, order: &[String], slides: &BTreeMap<String, Slide>) -> Vec<String> {
    let meets = |id: &String| {
        slides.get(id).is_some_and(|s| {
            t.binds.iter().any(|b| b.slide_ids(order).contains(id) && !readings(b, s).is_empty())
        })
    };
    order.iter().filter(|id| meets(id)).cloned().collect()
}

/// What a binding's property holds at each place on a slide that can take it.
fn readings(b: &Bind, slide: &Slide) -> Vec<Value> {
    if b.prop == "layout" {
        return vec![json!(slide.layout)];
    }
    slide.all_elements().filter(|e| b.matches(e)).filter_map(|e| read_prop(e, &b.prop)).collect()
}

/// What a binding's property holds: the first place it reaches that is set, else the first. A
/// property set somewhere says more than one left to its default.
fn reading(b: &Bind, order: &[String], slides: &BTreeMap<String, Slide>) -> Option<Value> {
    let on = b.slide_ids(order).iter().filter_map(|id| slides.get(id));
    let mut values = on.flat_map(|slide| readings(b, slide));
    let first = values.next()?;
    let set = if first.is_null() { values.find(|v| !v.is_null()) } else { None };
    Some(set.unwrap_or(first))
}

/// Where the control stands for the deck as it is: the value whose every binding the deck holds, or
/// else the one its first binding reads as. `None` when that property holds nothing the control can
/// show, such as a size left to the layout or one off the slider's scale.
pub fn standing(t: &Tweak, order: &[String], slides: &BTreeMap<String, Slide>) -> Option<Value> {
    let read: Vec<Option<Value>> = t.binds.iter().map(|b| reading(b, order, slides)).collect();
    let held = |v: &Value, binds: usize| {
        position(t, v).is_ok_and(|key| {
            t.binds.iter().zip(&read).take(binds).all(|(b, now)| {
                match (now, target(b, key.as_deref(), v)) {
                    (Some(now), Ok(set)) => alike(now, &set),
                    // A binding that meets nothing says nothing.
                    (None, _) => true,
                    _ => false,
                }
            })
        })
    };
    let first = read.first()?.as_ref()?;
    let choices: Vec<Value> = match &t.control {
        Control::Slider { min, max, .. } => {
            // The very number it was set to, while the deck still holds what that wrote.
            if held(&t.value, 1) {
                return Some(t.value.clone());
            }
            let b = &t.binds[0];
            let scale = b.scale.unwrap_or(1.0);
            let v = (first.as_f64()? - b.offset.unwrap_or(0.0)) / scale;
            // `target` writes three decimals, so an end of the scale can read back a little past it.
            let slack = 0.0006 / scale.abs();
            let on_scale = v.is_finite() && v >= min - slack && v <= max + slack && min <= max;
            return on_scale.then(|| number(((v * 1000.0).round() / 1000.0).clamp(*min, *max)));
        }
        Control::Toggle => vec![json!(true), json!(false)],
        Control::Choice { options } => options.iter().map(|o| json!(o)).collect(),
    };
    let every = choices.iter().find(|v| held(v, t.binds.len()));
    every.or_else(|| choices.iter().find(|v| held(v, 1))).cloned()
}

/// Whether two values are the same, a whole number and its fraction (`2` and `2.0`) included.
fn alike(a: &Value, b: &Value) -> bool {
    a == b || a.as_f64().is_some_and(|n| b.as_f64() == Some(n))
}

/// Where the control stands, as a value it can hold: the low end, off or the first option when
/// the deck holds none of its values.
pub fn current(t: &Tweak, order: &[String], slides: &BTreeMap<String, Slide>) -> Value {
    standing(t, order, slides).unwrap_or_else(|| match &t.control {
        Control::Slider { min, .. } => number(*min),
        Control::Toggle => json!(false),
        Control::Choice { options } => options.first().map_or(Value::Null, |o| json!(o)),
    })
}

fn read_prop(e: &Element, prop: &str) -> Option<Value> {
    if let Some(side) = prop.strip_prefix("box.") {
        let r#box = e.place.own_box()?;
        return Some(json!(match side {
            "x" => r#box.x,
            "y" => r#box.y,
            "w" => r#box.w,
            _ => r#box.h,
        }));
    }
    if prop == "build" {
        return Some(e.build.map_or(Value::Null, |b| json!(b)));
    }
    Some(e.style.get(prop.strip_prefix("style.")?).cloned().unwrap_or(Value::Null))
}

/// Set the tweak to `value` on `slides`: every bound property takes its value. Returns the ids of
/// the slides that changed, in deck order; nothing changes on an error.
pub fn apply(
    t: &mut Tweak,
    value: Value,
    order: &[String],
    slides: &mut BTreeMap<String, Slide>,
) -> Result<Vec<String>, String> {
    let key = position(t, &value)?;
    let mut next = slides.clone();
    for b in &t.binds {
        let v = target(b, key.as_deref(), &value)?;
        for id in b.slide_ids(order) {
            let Some(slide) = next.get_mut(id) else { continue };
            set_on_slide(slide, b, &v)?;
        }
    }
    let changed: Vec<String> =
        order.iter().filter(|id| next.get(*id) != slides.get(*id)).cloned().collect();
    for id in &changed {
        let problems = next[id].problems();
        if !problems.is_empty() {
            return Err(format!("slide `{id}` would not be valid: {}", problems.join(" ")));
        }
    }
    *slides = next;
    t.value = value;
    Ok(changed)
}

fn set_on_slide(slide: &mut Slide, b: &Bind, v: &Value) -> Result<(), String> {
    if b.prop == "layout" {
        let Some(layout) = v.as_str() else {
            return Err("a layout is a name, such as `exhibit`".into());
        };
        slide.layout = layout.to_string();
        return Ok(());
    }
    fn visit(list: &mut [Element], b: &Bind, v: &Value) -> Result<(), String> {
        for e in list {
            if b.matches(e) {
                set_on_element(e, &b.prop, v)?;
            }
            if let Body::Group { children } | Body::Box { children, .. } = &mut e.body {
                visit(children, b, v)?;
            }
        }
        Ok(())
    }
    visit(&mut slide.elements, b, v)
}

fn set_on_element(e: &mut Element, prop: &str, v: &Value) -> Result<(), String> {
    if let Some(side) = prop.strip_prefix("box.") {
        // An element placed by its zone has no box to move; the binding passes it by.
        let Some(r#box) = e.place.own_box_mut() else { return Ok(()) };
        let n = v.as_f64().ok_or("a box side is a number of inches")?;
        match side {
            "x" => r#box.x = n,
            "y" => r#box.y = n,
            "w" => r#box.w = n,
            _ => r#box.h = n,
        }
        return Ok(());
    }
    if prop == "build" {
        e.build = match v {
            Value::Null => None,
            v => Some(
                v.as_f64()
                    .filter(|n| n.fract() == 0.0 && (0.0..=f64::from(u32::MAX)).contains(n))
                    .map(|n| n as u32)
                    .ok_or("a build step is a whole number")?,
            ),
        };
        return Ok(());
    }
    let key = prop.strip_prefix("style.").unwrap_or(prop);
    match v {
        Value::Null => {
            e.style.remove(key);
        }
        Value::String(_) | Value::Number(_) => {
            e.style.insert(key.to_string(), v.clone());
        }
        _ => return Err(format!("a style `{key}` is a token name or a number")),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slides() -> (Vec<String>, BTreeMap<String, Slide>) {
        let a: Slide = serde_json::from_value(json!({"id":"a","layout":"title-only","elements":[
            {"id":"t","zone":"title","type":"text","text":"One"},
            {"id":"g","type":"group","box":{"x":0,"y":0,"w":4,"h":2},"children":[
                {"id":"r","box":{"x":1,"y":1,"w":1,"h":1},"type":"shape","shape":"rect"}]}]}))
        .unwrap();
        let b: Slide = serde_json::from_value(json!({"id":"b","layout":"exhibit","elements":[
            {"id":"t2","zone":"title","type":"text","text":"Two"}]}))
        .unwrap();
        (vec!["a".into(), "b".into()], [("a".into(), a), ("b".into(), b)].into())
    }

    fn tweak(control: Value, binds: Value, value: Value) -> Tweak {
        serde_json::from_value(
            json!({"id":"k","label":"Title size","control":control,"value":value,"binds":binds}),
        )
        .unwrap()
    }

    #[test]
    fn a_slider_sets_every_title_in_the_deck() {
        let (order, mut s) = slides();
        let mut t = tweak(
            json!({"kind":"slider","min":20,"max":40,"unit":"pt"}),
            json!([{"zone":"title","prop":"style.size"}]),
            json!(28),
        );
        check(&t, &order, &s).unwrap();
        let changed = apply(&mut t, json!(32), &order, &mut s).unwrap();
        assert_eq!(changed, ["a", "b"]);
        assert_eq!(s["a"].element("t").unwrap().style["size"], json!(32));
        assert_eq!(s["b"].element("t2").unwrap().style["size"], json!(32));
        assert_eq!(t.value, json!(32));
        assert!(apply(&mut t, json!(80), &order, &mut s).is_err());
    }

    #[test]
    fn scale_offset_toggles_and_choices_map_values() {
        let (order, mut s) = slides();
        let mut gap = tweak(
            json!({"kind":"slider","min":0,"max":1}),
            json!([{"slides":["a"],"elements":["r"],"prop":"box.x","scale":2,"offset":0.5}]),
            json!(0),
        );
        check(&gap, &order, &s).unwrap();
        apply(&mut gap, json!(0.25), &order, &mut s).unwrap();
        let r#box = *s["a"].element("r").unwrap().place.own_box().unwrap();
        assert_eq!(r#box.x, 1.0);

        let mut accent = tweak(
            json!({"kind":"toggle"}),
            json!([{"type":"shape","prop":"style.fill","values":{"on":"accent","off":null}}]),
            json!(false),
        );
        check(&accent, &order, &s).unwrap();
        apply(&mut accent, json!(true), &order, &mut s).unwrap();
        assert_eq!(s["a"].element("r").unwrap().style["fill"], "accent");
        apply(&mut accent, json!(false), &order, &mut s).unwrap();
        assert!(s["a"].element("r").unwrap().style.get("fill").is_none());

        let mut layout = tweak(
            json!({"kind":"choice","options":["exhibit","exhibit-rail"]}),
            json!([{"slides":["b"],"prop":"layout"}]),
            json!("exhibit"),
        );
        check(&layout, &order, &s).unwrap();
        assert_eq!(apply(&mut layout, json!("exhibit-rail"), &order, &mut s).unwrap(), ["b"]);
        assert_eq!(s["b"].layout, "exhibit-rail");
        assert!(apply(&mut layout, json!("cover"), &order, &mut s).is_err());
    }

    #[test]
    fn the_ends_of_a_scaled_slider_read_back() {
        let (order, mut s) = slides();
        let mut t = tweak(
            json!({"kind":"slider","min":0,"max":100}),
            json!([{"elements":["r"],"prop":"box.x","scale":0.0138889}]),
            json!(0),
        );
        apply(&mut t, json!(100), &order, &mut s).unwrap();
        assert_eq!(standing(&t, &order, &s), Some(json!(100)));
        apply(&mut t, json!(50), &order, &mut s).unwrap();
        assert_eq!(standing(&t, &order, &s), Some(json!(50)));
        apply(&mut t, json!(100), &order, &mut s).unwrap();
        assert_eq!(touched(&t, &order, &s), ["a"]);
        t.control = Control::Slider { min: 0.0, max: 50.0, step: None, unit: None };
        assert_eq!(standing(&t, &order, &s), None);
        // A side written as a whole number reads back as the one it was given.
        let values = json!([{"elements":["r"],"prop":"box.x","values":{"on":2,"off":1}}]);
        let mut t = tweak(json!({"kind":"toggle"}), values, json!(false));
        apply(&mut t, json!(true), &order, &mut s).unwrap();
        assert_eq!(standing(&t, &order, &s), Some(json!(true)));
        // Two options that differ only in the second binding are told apart.
        let binds = json!([
            {"elements":["r"],"prop":"style.fill","values":{"calm":"muted","bold":"accent","loud":"accent"}},
            {"elements":["r"],"prop":"style.size","values":{"calm":12,"bold":14,"loud":20}}]);
        let choice = json!({"kind":"choice","options":["calm","bold","loud"]});
        let mut t = tweak(choice, binds, json!("calm"));
        apply(&mut t, json!("loud"), &order, &mut s).unwrap();
        assert_eq!(standing(&t, &order, &s), Some(json!("loud")));
    }

    #[test]
    fn current_reads_the_control_back_from_the_deck() {
        let (order, s) = slides();
        let t = tweak(
            json!({"kind":"slider","min":0,"max":1}),
            json!([{"elements":["r"],"prop":"box.x","scale":2,"offset":0.5}]),
            json!(0),
        );
        assert_eq!(current(&t, &order, &s), json!(0.25));
        assert_eq!(reach(&t, &order), ["a", "b"]);
        let t = tweak(
            json!({"kind":"choice","options":["exhibit","title-only"]}),
            json!([{"slides":["a"],"prop":"layout"}]),
            json!("exhibit"),
        );
        assert_eq!(current(&t, &order, &s), "title-only");
        assert_eq!(reach(&t, &order), ["a"]);
        let t = tweak(
            json!({"kind":"toggle"}),
            json!([{"type":"shape","prop":"style.fill","values":{"on":"accent","off":null}}]),
            json!(true),
        );
        assert_eq!(current(&t, &order, &s), false);
    }

    #[test]
    fn a_slider_sets_build_steps_and_bad_controls_never_panic() {
        let (order, mut s) = slides();
        let mut t = tweak(
            json!({"kind":"slider","min":0,"max":3,"step":1}),
            json!([{"elements":["r"],"prop":"build"}]),
            json!(0),
        );
        apply(&mut t, json!(2), &order, &mut s).unwrap();
        assert_eq!(s["a"].element("r").unwrap().build, Some(2));
        let upside = tweak(
            json!({"kind":"slider","min":40,"max":20}),
            json!([{"elements":["r"],"prop":"box.x"}]),
            json!(0),
        );
        assert_eq!(current(&upside, &order, &s), json!(40));
        let empty =
            tweak(json!({"kind":"choice","options":[]}), json!([{"prop":"layout"}]), json!("a"));
        assert_eq!(current(&empty, &order, &s), Value::Null);
    }

    #[test]
    fn check_refuses_bindings_that_cannot_work() {
        let (order, s) = slides();
        let bad = |control: Value, binds: Value, value: Value| {
            check(&tweak(control, binds, value), &order, &s).unwrap_err()
        };
        let slider = json!({"kind":"slider","min":0,"max":1});
        assert!(
            bad(slider.clone(), json!([{"prop":"style.font"}]), json!(0)).contains("not one of")
        );
        assert!(
            bad(slider.clone(), json!([{"zone":"main","prop":"box.x"}]), json!(0))
                .contains("nothing")
        );
        assert!(bad(slider.clone(), json!([{"prop":"box.x"}]), json!(0)).contains("layout"));
        assert!(
            bad(slider.clone(), json!([{"zone":"title","prop":"layout"}]), json!(0))
                .contains("layout")
        );
        assert!(
            bad(slider.clone(), json!([{"slides":["zz"],"zone":"title","prop":"build"}]), json!(0))
                .contains("zz")
        );
        assert!(
            bad(slider, json!([{"zone":"title","prop":"build"}]), json!(3)).contains("from 0 to 1")
        );
        assert!(
            bad(
                json!({"kind":"toggle"}),
                json!([{"zone":"title","prop":"style.color","values":{"on":"accent"}}]),
                json!(true)
            )
            .contains("`off`")
        );
        assert!(
            bad(json!({"kind":"choice","options":["a"]}), json!([{"prop":"layout"}]), json!("a"))
                .contains("two options")
        );
    }

    #[test]
    fn a_change_that_breaks_a_slide_changes_nothing() {
        let (order, mut s) = slides();
        let before = s.clone();
        let mut t = tweak(
            json!({"kind":"slider","min":0,"max":10}),
            json!([{"elements":["r"],"prop":"box.w","scale":1e308,"offset":1e308}]),
            json!(0),
        );
        assert!(apply(&mut t, json!(10), &order, &mut s).is_err());
        assert_eq!(s, before);
        assert_eq!(t.value, json!(0));
    }
}
