//! One self-contained HTML file: every slide as the same SVG the canvas draws, the pack's fonts
//! inlined, transitions, and a presenter view with notes, the next slide and a timer. It fetches
//! nothing: a Content-Security-Policy allows only what the file itself holds.

use std::fmt::Write;

use deck_model::{Element, Transition};
use deck_model::{fonts, markup};

use crate::media::base64;
use crate::svg::FALLBACK;
use crate::xml::esc;

/// One slide of the HTML deck.
pub struct HtmlSlide<'a> {
    /// The slide drawn by [`crate::svg::slide`].
    pub svg: &'a str,
    pub title: Option<&'a str>,
    /// Speaker notes in the light markup, shown only in the presenter view.
    pub notes: Option<&'a str>,
    pub transition: Option<&'a Transition>,
    /// The elements that appear one step at a time, from [`steps`].
    pub steps: Vec<(u32, &'a str)>,
}

/// The elements that appear when presenting, inside groups too, each with the step it comes in on.
pub fn steps(elements: &[Element]) -> Vec<(u32, &str)> {
    let mut out = Vec::new();
    for e in elements {
        if let Some(step) = e.build.filter(|b| *b > 0) {
            out.push((step, e.id.as_str()));
        }
        out.extend(steps(e.children()));
    }
    out
}

/// A font file to inline, by family and weight.
pub struct FontFace<'a> {
    pub family: &'a str,
    pub weight: u16,
    pub ttf: &'a [u8],
}

/// The upright faces of `families` that stand for regular and bold, the two weights the slide SVGs
/// use, and those of the fallback font when a family has none. Faces that are not plain TrueType or OpenType files are left out.
pub fn faces(
    db: &svg2pdf::usvg::fontdb::Database,
    families: &[&str],
) -> Vec<(String, u16, Vec<u8>)> {
    use svg2pdf::usvg::fontdb::Style;
    let mut out: Vec<(String, u16, Vec<u8>)> = Vec::new();
    // Add the faces that stand for regular and bold; false when the family has none.
    let mut add = |family: &str| {
        let own: Vec<_> = db
            .faces()
            .filter(|f| f.style == Style::Normal && f.index == 0)
            .filter(|f| f.families.iter().any(|(name, _)| name == family))
            .collect();
        for bold in [false, true] {
            let Some(face) = own.iter().min_by_key(|f| fonts::weight_order(f.weight.0, bold))
            else {
                return false;
            };
            let weight = face.weight.0;
            if !out.iter().any(|(f, w, _)| f == family && *w == weight)
                && let Some(data) = db.with_face_data(face.id, |data, _| data.to_vec())
            {
                out.push((family.to_string(), weight, data));
            }
        }
        true
    };
    let missing = families.iter().filter(|family| !add(family)).count();
    if missing > 0 {
        add(FALLBACK);
    }
    out.sort_by(|a, b| (&a.0, a.1).cmp(&(&b.0, b.1)));
    out
}

/// Speaker notes as HTML: paragraphs, bullets and bold, every character escaped.
fn notes_html(notes: &str) -> String {
    let mut out = String::new();
    for p in markup::parse(notes) {
        let mut line = String::new();
        for run in &p.runs {
            if run.bold {
                let _ = write!(line, "<strong>{}</strong>", esc(&run.text));
            } else {
                line.push_str(&esc(&run.text));
            }
        }
        if p.bullet > 0 {
            let _ = write!(out, "<p class=\"b{}\">\u{2022} {line}</p>", p.bullet.min(3));
        } else if !line.trim().is_empty() {
            let _ = write!(out, "<p>{line}</p>");
        }
    }
    out
}

/// Only the transition kinds the player knows, with a duration it can hold.
fn transition(t: Option<&Transition>) -> (String, u32) {
    match t {
        Some(t) if ["fade", "push"].contains(&t.kind.as_str()) => {
            (t.kind.clone(), t.ms.unwrap_or(300).clamp(50, 2000))
        }
        _ => ("none".into(), 0),
    }
}

const STYLE: &str = r#"
:root{color-scheme:light dark;--bg:#111;--fg:#eee;--muted:#999}
*{box-sizing:border-box}
html,body{margin:0;height:100%;background:var(--bg);color:var(--fg);font-family:Inter,system-ui,sans-serif}
.stage{position:fixed;inset:0;display:grid;place-items:center;overflow:hidden}
.frame{position:relative;overflow:hidden;width:min(100vw,calc(100vh*16/9));aspect-ratio:16/9}
.slide{position:absolute;inset:0;visibility:hidden}
.slide svg{width:100%;height:100%;display:block}
.slide.on{visibility:visible;z-index:1}
[data-id]{transition:opacity 250ms ease}
[data-id].wait{opacity:0;transition:none}
.fade .on{animation:fade var(--ms) ease}
.fade .left{animation:stay var(--ms)}
.push .on{animation:in var(--ms) ease}
.push .left{animation:out var(--ms) ease}
@keyframes fade{from{opacity:0}}
@keyframes stay{from,to{visibility:visible}}
@keyframes in{from{transform:translateX(calc(var(--way)*100%))}}
@keyframes out{from{visibility:visible}to{visibility:visible;transform:translateX(calc(var(--way)*-100%))}}
@media (prefers-reduced-motion:reduce){.slide{animation:none!important}[data-id]{transition:none}}
.blank{display:none;position:fixed;inset:0;z-index:2;background:#000}
.blank.black,.blank.white{display:block}
.blank.white{background:#fff}
body.presenter .blank{display:none}
.stage{user-select:none}
.hint{position:fixed;bottom:8px;right:12px;font-size:12px;color:var(--muted)}
.sr{position:absolute;width:1px;height:1px;overflow:hidden;clip:rect(0 0 0 0)}
body.presenter .stage{display:none}
.presenter-view{display:none}
body.presenter .presenter-view{display:grid;grid-template-columns:3fr 2fr;grid-template-rows:auto 1fr;gap:16px;padding:16px;height:100%}
.pv-now,.pv-next{background:#000;position:relative;aspect-ratio:16/9;width:100%}
.pv-now svg,.pv-next svg{width:100%;height:100%;display:block}
.pv-side{display:flex;flex-direction:column;gap:12px;min-height:0}
.pv-clock{font-size:28px;font-variant-numeric:tabular-nums}
.pv-count{color:var(--muted)}
.pv-notes{grid-column:1/3;overflow:auto;font-size:20px;line-height:1.45;max-width:70ch}
.pv-notes .b2{margin-left:1.5em}.pv-notes .b3{margin-left:3em}
.pv-side button{align-self:flex-start}
button{font:inherit;color:inherit;background:#333;border:1px solid #555;border-radius:6px;padding:4px 10px}
"#;

const SCRIPT: &str = r#"
(()=>{
const stage=document.querySelector('.stage');
const slides=[...stage.querySelectorAll('.slide')];
const notes=[...document.querySelectorAll('template.notes')].map(t=>t.innerHTML);
// For each slide, the elements that appear when presenting: [step, element id].
const steps=slides.map(s=>JSON.parse(s.dataset.steps||'[]'));
const levels=steps.map(all=>[...new Set(all.map(s=>s[0]))].sort((a,b)=>a-b));
const live=document.getElementById('live'),blank=document.querySelector('.blank');
const pause=document.querySelector('.pv-pause');
const n=slides.length;
let peer=null,digits='';
// Where the talk is, and its timer: the time held, and when it last started.
let t={at:0,step:0,blank:'',held:0,since:Date.now()};
// Whether this window was opened as the presenter view of another.
const beside=!!window.opener&&location.hash.includes('presenter');
const inPresenter=()=>document.body.classList.contains('presenter');
const fromHash=()=>{const m=/^#(\d+)/.exec(location.hash);return m?Math.min(Math.max(+m[1]-1,0),n-1):0};
// Hide what has not appeared yet after `step` steps of slide `i`.
function veil(root,i,step){
  const reached=step>0?(levels[i][step-1]??Infinity):0;
  const late=new Set(steps[i].filter(s=>s[0]>reached).map(s=>s[1]));
  // A chart's title and source are drawn beside it, as `<id>#exhibit` and `<id>#source`.
  root.querySelectorAll('[data-id]').forEach(el=>el.classList.toggle('wait',late.has(el.dataset.id.split('#')[0])));
}
// file:// pages have no origin to name, so the receiver checks the sending window instead.
function send(message){
  if(peer&&!peer.closed)peer.postMessage(message,'*');
  if(window.opener)window.opener.postMessage(message,'*');
}
// `echo` is false for a move that came from the other window; `instant` skips the transition.
function show(next,echo=true,instant=false){
  const from=t.at;
  t={...t,...next};
  t.at=Math.min(Math.max(t.at,0),n-1);
  t.step=Math.min(Math.max(t.step,0),levels[t.at].length);
  const on=slides[t.at];
  if(t.at!==from||instant){
    // A slide's transition is how it comes in, whichever way the deck is moving.
    // Under a presenter view in this window nothing plays, or it would when the slides are back.
    const still=instant||inPresenter();
    stage.className='stage '+(still?'':on.dataset.kind);
    stage.style.setProperty('--ms',on.dataset.ms+'ms');
    stage.style.setProperty('--way',t.at<from?-1:1);
    slides.forEach((s,k)=>{
      s.classList.toggle('on',k===t.at);
      s.classList.toggle('left',!still&&k===from&&k!==t.at);
      s.setAttribute('aria-hidden',k===t.at?'false':'true');
      // The slide being left keeps what is on it while it goes.
      if(still||k!==from)veil(s,k,k<t.at?Infinity:0);
    });
    history.replaceState(null,'',location.hash.includes('presenter')?'#'+(t.at+1)+'-presenter':'#'+(t.at+1));
    live.textContent='Slide '+(t.at+1)+' of '+n+(on.dataset.title?': '+on.dataset.title:'');
  }
  veil(on,t.at,t.step);
  blank.className='blank '+t.blank;
  if(inPresenter())paint();
  tick();
  if(echo)send({deckTalk:t});
}
const forward=()=>show(t.blank?{blank:''}:t.step<levels[t.at].length?{step:t.step+1}:t.at<n-1?{at:t.at+1,step:0}:{});
const back=()=>show(t.blank?{blank:''}:t.step>0?{step:t.step-1}:t.at>0?{at:t.at-1,step:levels[t.at-1].length}:{});
const open=i=>show({at:i,step:0,blank:''});
const cover=c=>show({blank:t.blank===c?'':c});
const restart=()=>show({held:0,since:t.since===null?null:Date.now()});
const hold=()=>show(t.since===null?{since:Date.now()}:{held:t.held+Date.now()-t.since,since:null});
// A copy of a slide with ids of its own, so gradients and clips in embeds still resolve while
// the original sits in the hidden stage.
function copy(into,i,prefix,step){
  const c=slides[i].cloneNode(true),ids=new Map();
  c.querySelectorAll('[id]').forEach(el=>{ids.set(el.id,prefix+el.id);el.id=prefix+el.id});
  if(ids.size)c.querySelectorAll('*').forEach(el=>{
    for(const a of [...el.attributes]){
      let v=a.value.replace(/url\(#([^)]+)\)/g,(m,id)=>ids.has(id)?'url(#'+ids.get(id)+')':m);
      if(/(^|:)href$/.test(a.name)&&v[0]==='#'&&ids.has(v.slice(1)))v='#'+ids.get(v.slice(1));
      if(v!==a.value)el.setAttribute(a.name,v);
    }
  });
  veil(c,i,step);
  into.replaceChildren(...c.childNodes);
}
let painted='';
function paint(){
  const now=document.querySelector('.pv-now'),next=document.querySelector('.pv-next');
  const steps=levels[t.at].length;
  document.querySelector('.pv-count').textContent='Slide '+(t.at+1)+' of '+n+(steps?', step '+t.step+' of '+steps:'')+(t.blank?', the screen is '+t.blank:'');
  if(painted===t.at+' '+t.step)return;
  copy(now,t.at,'pv-now-',t.step);
  if(painted.split(' ')[0]!==''+t.at){
    if(t.at+1<n)copy(next,t.at+1,'pv-next-',Infinity);else next.replaceChildren();
    const words=document.querySelector('.pv-notes');
    words.innerHTML=notes[t.at]||'<p>No notes for this slide.</p>';
    words.scrollTop=0;
  }
  painted=t.at+' '+t.step;
}
function tick(){
  const s=Math.floor((t.held+(t.since===null?0:Date.now()-t.since))/1000),two=v=>String(v).padStart(2,'0');
  document.querySelector('.pv-clock').textContent=(s<3600?'':Math.floor(s/3600)+':')+two(Math.floor(s/60)%60)+':'+two(s%60);
  const says=t.since===null?'Resume':'Pause';
  if(pause.textContent!==says)pause.textContent=says;
}
function presenter(){
  if(beside)return;
  // A second window when the browser allows it; otherwise this window becomes the presenter view.
  const w=window.open(location.href.split('#')[0]+'#'+(t.at+1)+'-presenter','deck-presenter');
  if(w){peer=w}else{document.body.classList.toggle('presenter');painted='';show({})}
}
// Only the presenter window this deck opened, or the deck that opened it, may move the slides.
addEventListener('message',e=>{
  const ours=(peer&&e.source===peer)||(window.opener&&e.source===window.opener);
  if(!ours||!e.data)return;
  if(e.data.deckHello)send({deckTalk:t});
  const to=e.data.deckTalk;
  if(!to||typeof to.at!=='number'||typeof to.step!=='number'||typeof to.held!=='number')return;
  show({at:to.at,step:to.step,held:to.held,blank:['black','white'].includes(to.blank)?to.blank:'',since:typeof to.since==='number'?to.since:null},false);
});
addEventListener('keydown',e=>{
  if(e.metaKey||e.ctrlKey||e.altKey||e.key==='Shift')return;
  const k=e.key.length===1?e.key.toLowerCase():e.key;
  if((k===' '||k==='Enter')&&e.target.closest&&e.target.closest('button'))return;
  const number=digits;
  digits=/^\d$/.test(k)?digits+k:'';
  if(k==='Enter'&&number)open(+number-1);
  else if(k===' '&&e.shiftKey)back();
  else if(['ArrowRight','ArrowDown','PageDown',' ','Enter','n'].includes(k))forward();
  else if(['ArrowLeft','ArrowUp','PageUp','Backspace','p'].includes(k))back();
  else if(k==='Home')open(0);
  else if(k==='End')open(n-1);
  else if(k==='b'||k==='.')cover('black');
  else if(k==='w'||k===',')cover('white');
  else if(k==='f'&&document.fullscreenElement)document.exitFullscreen();
  else if(k==='f'&&document.documentElement.requestFullscreen)document.documentElement.requestFullscreen().catch(()=>{});
  else if(k==='s')presenter();
  else if(k==='r')restart();
  else if(k==='Escape'&&inPresenter()&&!beside)document.body.classList.remove('presenter');
  else return;
  e.preventDefault();
});
stage.addEventListener('click',e=>e.clientX<innerWidth/3?back():forward());
blank.addEventListener('click',forward);
// Once played, a transition is over: the slide that was left goes.
stage.addEventListener('animationend',()=>{stage.className='stage';slides.forEach(s=>s.classList.remove('left'))});
// A press on a button leaves the keys with the slides.
document.querySelector('.presenter-view').addEventListener('mousedown',e=>{if(e.target.closest('button'))e.preventDefault()});
document.querySelector('.pv-reset').addEventListener('click',restart);
pause.addEventListener('click',hold);
addEventListener('hashchange',()=>open(fromHash()));
if(location.hash.includes('presenter'))document.body.classList.add('presenter');
show({at:fromHash()},false,true);
if(window.opener)window.opener.postMessage({deckHello:true},'*');
setInterval(tick,250);
})();
"#;

/// Write the HTML deck. `fonts` are inlined as `@font-face` rules.
pub fn write(
    title: &str,
    author: Option<&str>,
    slides: &[HtmlSlide],
    fonts: &[FontFace],
) -> String {
    let mut out = String::new();
    let _ = write!(
        out,
        "<!DOCTYPE html>\n<html lang=\"en\"><head><meta charset=\"utf-8\">\
<meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\
<meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; font-src data:; img-src data:\">\
<meta name=\"generator\" content=\"deck-canvas\">{}<title>{}</title><style>",
        author
            .map(|a| format!("<meta name=\"author\" content=\"{}\">", esc(a)))
            .unwrap_or_default(),
        esc(title)
    );
    for f in fonts {
        let _ = write!(
            out,
            "@font-face{{font-family:\"{}\";font-weight:{};src:url(data:font/ttf;base64,{}) format(\"truetype\")}}",
            f.family.replace(['"', '\\', '<'], ""),
            f.weight,
            base64(f.ttf)
        );
    }
    out.push_str(STYLE);
    out.push_str("</style></head><body><div class=\"stage\" aria-roledescription=\"slide deck\"><div class=\"frame\">");
    for (i, s) in slides.iter().enumerate() {
        let (kind, ms) = transition(s.transition);
        let title = s.title.unwrap_or("");
        let steps = if s.steps.is_empty() {
            String::new()
        } else {
            format!(" data-steps=\"{}\"", esc(&serde_json::json!(s.steps).to_string()))
        };
        let _ = write!(
            out,
            "<section class=\"slide\" data-kind=\"{kind}\" data-ms=\"{ms}\" role=\"group\" aria-roledescription=\"slide\" aria-label=\"Slide {} of {}{}\" data-title=\"{}\"{steps} aria-hidden=\"true\">{}</section>",
            i + 1,
            slides.len(),
            if title.is_empty() { String::new() } else { format!(": {}", esc(title)) },
            esc(title),
            s.svg
        );
    }
    out.push_str("</div></div><div class=\"blank\"></div>");
    for s in slides {
        let _ = write!(
            out,
            "<template class=\"notes\">{}</template>",
            notes_html(s.notes.unwrap_or(""))
        );
    }
    out.push_str(
        "<div class=\"presenter-view\"><div class=\"pv-now\"></div><div class=\"pv-side\">\
<div class=\"pv-clock\" aria-label=\"Time since the start\">00:00</div><div class=\"pv-count\"></div>\
<button class=\"pv-pause\" type=\"button\">Pause</button>\
<button class=\"pv-reset\" type=\"button\">Restart timer</button><div class=\"pv-next\" aria-label=\"Next slide\"></div></div>\
<div class=\"pv-notes\" aria-label=\"Speaker notes\"></div></div>\
<div id=\"live\" class=\"sr\" aria-live=\"polite\"></div>\
<div class=\"hint\" aria-hidden=\"true\">\u{2190} \u{2192} move \u{00b7} F full screen \u{00b7} S presenter view \u{00b7} B blank screen</div><script>",
    );
    out.push_str(SCRIPT);
    out.push_str("</script></body></html>\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="1280" height="720" viewBox="0 0 1280 720"><text>Hi</text></svg>"#;

    #[test]
    fn a_family_that_is_not_there_brings_the_fallback() {
        let mut db = svg2pdf::usvg::fontdb::Database::new();
        let fonts = concat!(env!("CARGO_MANIFEST_DIR"), "/../../packs/neutral/fonts");
        db.load_font_file(format!("{fonts}/Inter-Bold.ttf")).unwrap();
        // The one weight there is, once.
        let of = |families: &[&str]| -> Vec<(String, u16)> {
            faces(&db, families).into_iter().map(|(f, w, _)| (f, w)).collect()
        };
        assert_eq!(of(&["Inter", "Inter"]), [("Inter".to_string(), 700)]);
        assert_eq!(of(&["Lark Serif"]), [("Inter".to_string(), 700)]);
    }

    #[test]
    fn regular_and_bold_faces_come_from_the_pack() {
        let mut db = svg2pdf::usvg::fontdb::Database::new();
        db.load_fonts_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../../packs/neutral/fonts"));
        let found: Vec<(String, u16)> = faces(&db, &["Inter"])
            .into_iter()
            .map(|(f, w, data)| {
                assert!(data.len() > 1000);
                (f, w)
            })
            .collect();
        assert_eq!(found, vec![("Inter".to_string(), 400), ("Inter".to_string(), 700)]);
        assert_eq!(faces(&db, &["Missing"]).len(), 2, "the fallback, Inter, in both weights");
    }

    #[test]
    fn elements_that_appear_are_found_inside_groups_too() {
        let elements: Vec<Element> = serde_json::from_value(serde_json::json!([
            {"id":"a","zone":"main","type":"text","text":"A","build":2},
            {"id":"b","zone":"main","type":"text","text":"B","build":0},
            {"id":"g","zone":"main","type":"group","children":[
                {"id":"c","box":{"x":0.0,"y":0.0,"w":1.0,"h":1.0},"type":"text","text":"C","build":1}]}
        ]))
        .unwrap();
        assert_eq!(steps(&elements), vec![(2, "a"), (1, "c")]);
    }

    #[test]
    fn a_self_contained_deck_with_notes_and_transitions() {
        let fade = Transition { kind: "fade".into(), ms: Some(9000) };
        let odd = Transition { kind: "spin".into(), ms: None };
        let html = write(
            "Pilot <draft>",
            Some("Pat & Lee"),
            &[
                HtmlSlide {
                    svg: SVG,
                    title: Some("Claims & waits"),
                    notes: Some("Open with **the ask**.\n- <script>"),
                    transition: Some(&fade),
                    steps: vec![(2, "e-\"b\""), (1, "e-a")],
                },
                HtmlSlide {
                    svg: SVG,
                    title: None,
                    notes: None,
                    transition: Some(&odd),
                    steps: Vec::new(),
                },
            ],
            &[FontFace { family: "Inter", weight: 400, ttf: b"font" }],
        );
        assert!(html.contains("<title>Pilot &lt;draft&gt;</title>"));
        assert!(html.contains("<meta name=\"author\" content=\"Pat &amp; Lee\">"));
        assert!(html.contains("Content-Security-Policy\" content=\"default-src 'none'"));
        assert!(html.contains(
            "font-family:\"Inter\";font-weight:400;src:url(data:font/ttf;base64,Zm9udA==)"
        ));
        assert_eq!(html.matches("<section class=\"slide").count(), 2);
        assert!(html.contains("data-kind=\"fade\" data-ms=\"2000\""), "durations are capped");
        assert!(html.contains("data-kind=\"none\" data-ms=\"0\""), "unknown kinds play as none");
        assert!(
            html.contains(
                r#" data-steps="[[2,&quot;e-\&quot;b\&quot;&quot;],[1,&quot;e-a&quot;]]""#
            )
        );
        assert_eq!(html.matches("data-steps=").count(), 1);
        assert!(html.contains("aria-label=\"Slide 1 of 2: Claims &amp; waits\""));
        assert!(html.contains(
            "<p>Open with <strong>the ask</strong>.</p><p class=\"b1\">\u{2022} &lt;script&gt;</p>"
        ));
        // Nothing reaches the network: the only URLs are data URLs and the SVG namespace.
        for bad in ["src=\"http", "href=\"http", "url(http", "@import", "fetch(", "XMLHttpRequest"]
        {
            assert!(!html.contains(bad), "{bad}");
        }
    }
}
