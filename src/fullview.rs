//! Milestone 21: the 3D view, the model alone on the whole window with every
//! control around it, as in a design viewer: stages and filters at the left, the
//! picture in the middle, the selected element at the right, the tools and the
//! timeline at the bottom. `#3d` at the end of an address opens it.
//!
//! No control is made twice: the page's own are moved into the view and put back
//! when it closes, so they keep their state and what they do. What a page does not
//! have (the item page has no filters) is simply not there.

/// The page's part: moving the controls, the browser's full screen, Esc.
pub const JS: &str = r##"
const $ = s => document.querySelector(s), v3 = $("#v3"), root = document.documentElement;
const side = document.createElement("aside"), dock = document.createElement("div"), win = document.createElement("span");
side.className = "v3side"; side.setAttribute("aria-label", "Stages and filters"); dock.className = "v3dock"; win.className = "grp g-win";
win.innerHTML = '<button type="button" data-win="side">Side panel</button><button type="button" data-win="full">Full screen</button><button type="button" data-win="close">Close</button>';
let moved = [], both = false;
const isOpen = () => v3.classList.contains("full");
const move = (e, to) => { if (!e) return; const c = document.createComment("3d"); e.before(c); moved.push([c, e]); to.append(e); };
const part = (name, ...els) => { els = els.filter(e => e); if (!els.length) return; const s = document.createElement("section"), h = document.createElement("h4"); h.textContent = name; s.append(h); side.append(s); els.forEach(e => move(e, s)); };
// the pages' tabs and a form that loads the page anew come back to this view
const links = on => document.querySelectorAll(".ptabs a, .slicers .reset, .slicers").forEach(a => { const k = a.matches("form") ? "action" : "href"; a.setAttribute(k, a.getAttribute(k).split("#")[0] + (on ? "#3d" : "")); });
const panel = on => { v3.classList.toggle("noside", !on); win.querySelector("[data-win=side]").setAttribute("aria-pressed", on); };
let viewer = null; import("/viewer/viewer.js").then(m => { viewer = m; });
// the picture has a new shape: draw it again, and fit the model into it unless one part is looked at
const redraw = () => requestAnimationFrame(() => {
  window.dispatchEvent(new Event("resize"));
  if (!$("#v3props h3")) try { viewer?.press("fit"); } catch { /* still starting: it fits the model itself */ }
});

function open() {
  if (isOpen()) return;
  const h = document.createElement("h3"); h.textContent = $("h1")?.textContent || "3D model"; side.replaceChildren(h);
  move($(".ptabs"), side); move($(".top5"), side);
  part("Stages", $("#strip") || $("#v3key")); part("Colours", $("#v3legend")); part("Filters", $(".slicers"));
  move($(".tl.card"), dock); const bar = $("#v3 .v3bar"); move(bar, dock); bar.append(win); move($("#v3 .v3help"), bar);
  v3.append(side, dock); v3.classList.add("full"); root.classList.add("v3on"); panel(innerWidth > 900); links(true);
  if (location.hash !== "#3d") history.replaceState(null, "", location.pathname + location.search + "#3d");
  redraw();
}
function close() {
  if (!isOpen()) return;
  win.remove(); moved.reverse().forEach(([c, e]) => c.replaceWith(e)); moved = []; side.remove(); dock.remove();
  v3.classList.remove("full"); root.classList.remove("v3on"); links(false); both = false;
  history.replaceState(null, "", location.pathname + location.search);
  if (document.fullscreenElement) document.exitFullscreen();
  redraw();
}
const fill = () => root.requestFullscreen ? root.requestFullscreen().catch(() => {}) : null;
document.addEventListener("click", e => {
  const b = e.target.closest("[data-win]"); if (!b) return;
  e.preventDefault();
  if (b.dataset.win === "open") { open(); if (b.dataset.fill !== undefined) { both = true; fill(); } }
  else if (b.dataset.win === "close") close();
  else if (b.dataset.win === "side") panel(v3.classList.contains("noside"));
  else if (document.fullscreenElement) document.exitFullscreen(); else fill();
});
document.addEventListener("fullscreenchange", () => {
  const on = !!document.fullscreenElement, b = win.querySelector("[data-win=full]");
  b.setAttribute("aria-pressed", on); b.classList.toggle("on", on);
  // who came here for the full screen goes back where they were; the browser takes the Esc
  if (!on && both) close(); else redraw();
});
// Esc first closes a drop-down, ends measuring or clears the selection, then leaves
document.addEventListener("keydown", e => {
  if (e.key === "Escape" && isOpen() && !v3.querySelector("details[open]:not(.slicer details)") && !$("#v3props h3") && !$("#v3mea:not([hidden])")) close();
}, true);
addEventListener("hashchange", () => location.hash === "#3d" ? open() : close());
if (location.hash === "#3d") open();
"##;

pub const CSS: &str = r#"
.v3open{position:absolute;right:10px;bottom:10px;z-index:3;background:var(--surface-1);color:var(--text-primary);border-color:var(--line);font-size:13px;padding:4px 10px}.v3open:hover{border-color:var(--text-secondary)}
.v3open::before{content:"";display:inline-block;width:14px;height:14px;margin-right:6px;vertical-align:-2px;background:currentColor;-webkit-mask:var(--ic) center/contain no-repeat;mask:var(--ic) center/contain no-repeat}
.studio .g-sel{right:140px}
.v3on,.v3on body{overflow:hidden}.v3on .toast{z-index:40;bottom:150px}.v3on .newdata{z-index:40}.v3on .dp,.v3on .rc,.v3on .shelf{display:none!important}
section#v3.full{position:fixed;inset:0;z-index:30;margin:0;padding:0;border:0;border-radius:0;height:auto;background:var(--v3-bg);display:grid;grid-template:minmax(0,1fr) auto/264px minmax(0,1fr) 304px}
#v3.full>h2,#v3.full>.cs,#v3.full .v3open{display:none!important}#v3.full .v3main{display:contents}
#v3.full .v3wrap{grid-area:1/1/2/-1;min-height:0;height:100%}#v3.full #v3c{height:100%;border:0;border-radius:0}
#v3.full .v3tools{top:12px;flex-direction:column}#v3.full:has(#v3props h3) .v3tools{right:316px}#v3.full .v3hud{left:282px}#v3.full.noside .v3hud{left:18px}
.v3side{grid-area:1/1/2/2;align-self:start;box-sizing:border-box;max-height:calc(100% - 24px);margin:12px 0 12px 12px;padding:12px;overflow:auto;scrollbar-width:thin;z-index:4;font-size:13px;background:var(--surface-1);border:1px solid var(--line);border-radius:10px;box-shadow:0 6px 18px rgba(0,0,0,.14)}
.noside .v3side{display:none}.v3side h3{margin:0 0 8px;font-size:15px}.v3side h4{margin:12px 0 6px;font-size:12px;font-weight:600;color:var(--text-secondary)}.v3side section:has(#v3legend:empty),.v3side section:has(#v3key[style*="none"]){display:none}
.v3side .ptabs{margin:0 0 8px}.v3side .ptabs a{flex:1;text-align:center}.v3side .top5 .kt:not(:first-child){display:none}.v3side .top5 .kt{flex-direction:row;align-items:baseline;gap:8px;border:0;padding:0;background:none}
.v3side .strip{flex-direction:column;gap:6px;margin:0}.v3side .strip .seg{flex-direction:row}.v3side .strip .seg button{padding:3px 8px}.v3side .strip .tiles{grid-auto-flow:row;grid-auto-columns:auto;grid-template-columns:minmax(0,1fr);gap:3px}
.v3side .strip .tile{grid-template-columns:minmax(0,1fr) auto 36px;padding:2px 8px;border-radius:6px;gap:8px}.v3side .strip .tn{grid-column:auto;font-size:13px}.v3side .strip .tile b{font-size:14px}.v3side .strip .tile span:not(.tn){text-align:right}
.v3side .slicers{flex-direction:column;align-items:stretch;gap:5px;margin:0}.v3side .slicer{display:grid;grid-template-columns:86px minmax(0,1fr);gap:6px;align-items:start}.v3side .slicer .sl{padding-top:5px;overflow-wrap:anywhere}.v3side .slicer details{min-width:0}.v3side .slicer summary{min-width:0;max-width:none;padding-top:3px;padding-bottom:3px}
.v3side .slicer .opts{position:static;box-shadow:none;max-height:190px;min-width:0;margin-top:4px}.v3side .slicers .reset{align-self:flex-start;padding:3px 10px}.v3side .lg{flex-direction:column;gap:5px}
#v3.full .v3props{grid-area:1/3/2/4;align-self:start;position:static;display:none;box-sizing:border-box;width:auto;height:auto;margin:122px 12px 12px 0;max-height:calc(100% - 134px);z-index:4;background:var(--surface-1);box-shadow:0 6px 18px rgba(0,0,0,.14)}#v3.full .v3props:has(h3){display:block}
.v3dock{grid-area:2/1/3/-1;position:relative;z-index:5;background:var(--surface-1);border-top:1px solid var(--line);padding:6px 14px}
.v3dock .tl.card{position:static;margin:0 0 4px;padding:0;border:0;background:none}
#v3.full .v3bar{margin:0;gap:4px 0;justify-content:center}.v3dock .grp{gap:2px;padding:0 7px}.v3dock .grp+.grp:not(.g-sel){border-left:1px solid var(--line)}.v3dock .grp>.sl{margin:0;font-size:11px}.v3dock .grp:has(>button)>.sl{display:none}
#v3.full .v3bar .side{display:flex}#v3.full .v3bar button{display:flex;flex-direction:column;align-items:center;gap:3px;min-width:46px;padding:5px 5px 3px;border-color:transparent;background:none;font-size:11px;line-height:1.2;white-space:nowrap}
#v3.full .v3bar button::before{content:"";width:20px;height:20px;background:currentColor;-webkit-mask:var(--ic) center/contain no-repeat;mask:var(--ic) center/contain no-repeat}
#v3.full .v3bar button:hover{background:var(--surface-0);border-color:var(--line)}#v3.full .v3bar button.on{background:color-mix(in srgb,var(--series-1) 16%,transparent);color:var(--text-primary);border-color:var(--series-1)}
#v3.full .grp:has(>select),#v3.full .g-lev{flex-direction:column;justify-content:center;gap:3px;min-width:112px}#v3.full .g-lev{display:grid;grid-template-columns:auto auto;justify-content:space-between}.v3dock .g-lev input{grid-column:1/-1;grid-row:2;width:124px!important;margin:2px 0}.v3dock .g-lev .cs{font-size:11px!important;margin:0}
#v3.full .v3bar:has(.g-blk) button{min-width:42px;padding:5px 3px 3px}.v3bar:has(.g-blk) .grp:has(>select)>select{width:120px}#v3.full .v3bar:has(.g-blk) .g-lev{min-width:96px}.v3dock .v3bar:has(.g-blk) .g-lev input{width:96px!important}.v3dock .v3bar:has(.g-blk) .grp{padding:0 5px}.v3dock .g-blk{align-self:center}.v3dock .g-blk .opts{top:auto;bottom:calc(100% + 10px)}#v3.full .v3help{position:relative;left:auto;bottom:auto;align-self:center;margin-left:9px}.v3dock .v3help summary{border:0;background:none;opacity:1;font-size:0;padding:5px 6px 3px;color:var(--text-primary)}.v3dock .v3help summary::after{content:none}.v3dock .v3help summary::before{content:"?\A Help";white-space:pre;display:block;text-align:center;font-size:11px;line-height:1.5}.v3dock .v3help summary::first-line{font-size:18px}.v3dock .v3help p{left:auto;right:0;bottom:calc(100% + 14px)}
#v3.full .g-sel{position:absolute;right:auto;left:50%;transform:translateX(-50%);bottom:calc(100% + 10px);z-index:3;padding:3px;background:var(--surface-1);border:1px solid var(--line);border-radius:10px;box-shadow:0 6px 18px rgba(0,0,0,.14)}#v3.full:not(:has(#v3props h3)) .onsel{display:none}
#v3.full:has(.v3wrap.holo){color-scheme:dark;color:#dff6ff;--surface-0:#0c2233;--surface-1:#071521;--text-primary:#dff6ff;--text-secondary:#8fb6c8;--line:#17405a;--series-1:#40b9ff;background:#020812}
[data-cmd=home]{--ic:url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 20 20' fill='none' stroke='black' stroke-width='1.6' stroke-linejoin='round'%3E%3Cpath d='M3 9.5 10 3.5l7 6V16.5H12V12H8v4.5H3z'/%3E%3C/svg%3E")}
[data-cmd=fit]{--ic:url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 20 20' fill='none' stroke='black' stroke-width='1.6'%3E%3Cpath d='M3 7V3h4M13 3h4v4M17 13v4h-4M7 17H3v-4M7 7h6v6H7z'/%3E%3C/svg%3E")}
[data-cmd=top]{--ic:url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 20 20' stroke='black' stroke-width='1.6'%3E%3Cpath d='M4 4h12v12H4z'/%3E%3C/svg%3E")}
[data-cmd=south]{--ic:url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 20 20' fill='none' stroke='black' stroke-width='1.2'%3E%3Cpath d='M4 4h12v12H4z'/%3E%3Cpath d='M3 16h14' stroke-width='4'/%3E%3C/svg%3E")}
[data-cmd=north]{--ic:url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 20 20' fill='none' stroke='black' stroke-width='1.2'%3E%3Cpath d='M4 4h12v12H4z'/%3E%3Cpath d='M3 4h14' stroke-width='4'/%3E%3C/svg%3E")}
[data-cmd=east]{--ic:url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 20 20' fill='none' stroke='black' stroke-width='1.2'%3E%3Cpath d='M4 4h12v12H4z'/%3E%3Cpath d='M16 3v14' stroke-width='4'/%3E%3C/svg%3E")}
[data-cmd=west]{--ic:url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 20 20' fill='none' stroke='black' stroke-width='1.2'%3E%3Cpath d='M4 4h12v12H4z'/%3E%3Cpath d='M4 3v14' stroke-width='4'/%3E%3C/svg%3E")}
[data-cmd=persp]{--ic:url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 20 20' fill='none' stroke='black' stroke-width='1.6' stroke-linejoin='round'%3E%3Cpath d='M3 3v14l14-4V7zM10 5v10M3 10h14'/%3E%3C/svg%3E")}
[data-cmd=shaded]{--ic:url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 20 20' stroke='black' stroke-width='1.4' stroke-linejoin='round'%3E%3Cpath d='M10 2.5 17 6v8l-7 3.500z' /%3E%3Cpath d='M10 2.500 3 6v8l7 3.500z' fill='none'/%3E%3C/svg%3E")}
[data-cmd=wire]{--ic:url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 20 20' fill='none' stroke='black' stroke-width='1.4' stroke-linejoin='round'%3E%3Cpath d='M10 2.500 17 6v8l-7 3.500L3 14V6zM3 6l7 3.500L17 6M10 9.500v8'/%3E%3C/svg%3E")}
[data-cmd=xray]{--ic:url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 20 20' fill='none' stroke='black' stroke-width='1.4' stroke-linejoin='round'%3E%3Cpath d='M10 2.500 17 6v8l-7 3.500L3 14V6z'/%3E%3Cpath d='M3 14l7-3.500L17 14M10 10.500v-8' stroke-dasharray='1.6 1.6'/%3E%3C/svg%3E")}
[data-cmd=holo]{--ic:url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 20 20' fill='none' stroke='black' stroke-width='1.4' stroke-linejoin='round'%3E%3Cpath d='M10 2 15 4.500v5L10 12 5 9.500v-5zM5 4.500 10 7l5-2.500M10 7v5M6 17.500h8M4 15l2 2.500M16 15l-2 2.500'/%3E%3C/svg%3E")}
[data-cmd=grid]{--ic:url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 20 20' fill='none' stroke='black' stroke-width='1.4'%3E%3Cpath d='M3 3h14v14H3zM7.700 3v14M12.300 3v14M3 7.700h14M3 12.300h14'/%3E%3C/svg%3E")}
[data-cmd=focus]{--ic:url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 20 20' fill='none' stroke='black' stroke-width='1.6'%3E%3Ccircle cx='10' cy='10' r='5'/%3E%3Cpath d='M10 1.500v5M10 13.500v5M1.500 10h5M13.500 10h5'/%3E%3C/svg%3E")}
[data-cmd=isolate]{--ic:url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 20 20' stroke='black' stroke-width='1.4'%3E%3Cpath d='M7 7h6v6H7z'/%3E%3Cpath d='M3 3h14v14H3z' fill='none' stroke-dasharray='2 2'/%3E%3C/svg%3E")}
[data-cmd=hide]{--ic:url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 20 20' fill='none' stroke='black' stroke-width='1.500'%3E%3Cpath d='M2 10s3-5 8-5 8 5 8 5-3 5-8 5-8-5-8-5zM3 17 17 3'/%3E%3C/svg%3E")}
[data-cmd=show]{--ic:url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 20 20' fill='none' stroke='black' stroke-width='1.500'%3E%3Cpath d='M2 10s3-5 8-5 8 5 8 5-3 5-8 5-8-5-8-5z'/%3E%3Ccircle cx='10' cy='10' r='2.500'/%3E%3C/svg%3E")}
[data-cmd=section]{--ic:url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 20 20' stroke='black' stroke-width='1.400' stroke-linejoin='round'%3E%3Cpath d='M3 6.500 8 4v11l-5 2.500z'/%3E%3Cpath d='M8 4h9v11H8M3 17.500l9 0 5-2.500' fill='none' stroke-dasharray='2 1.800'/%3E%3C/svg%3E")}
[data-cmd=measure]{--ic:url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 20 20' fill='none' stroke='black' stroke-width='1.400' stroke-linejoin='round'%3E%3Cpath d='M2 13 13 2l5 5L7 18zM5 10l2 2M7.500 7.500l3 3M10 5l2 2'/%3E%3C/svg%3E")}
[data-win=side]{--ic:url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 20 20' stroke='black' stroke-width='1.500'%3E%3Cpath d='M3 4h14v12H3z' fill='none'/%3E%3Cpath d='M3 4h5v12H3z'/%3E%3C/svg%3E")}
[data-win=full],[data-win=open]{--ic:url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 20 20' fill='none' stroke='black' stroke-width='2'%3E%3Cpath d='M3 7.500V3h4.500M12.500 3H17v4.500M17 12.500V17h-4.500M7.500 17H3v-4.500'/%3E%3C/svg%3E")}
[data-win=close]{--ic:url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 20 20' fill='none' stroke='black' stroke-width='1.800'%3E%3Cpath d='M4.500 4.500l11 11M15.500 4.500l-11 11'/%3E%3C/svg%3E")}
@media (max-width:900px){section#v3.full{grid-template-columns:minmax(0,1fr)}.v3side{width:min(264px,80vw)}#v3.full .v3props{grid-area:1/1/2/2;justify-self:end;width:min(280px,70vw)}#v3.full .v3bar{flex-wrap:nowrap;overflow-x:auto;justify-content:flex-start}.v3dock .grp{flex:none}.v3dock .g-win{order:-1;border-right:1px solid var(--line)}.v3dock .v3help{display:none}.v3dock .tl.card{flex-wrap:nowrap}}
@media (max-width:759px){#v3.full .v3props{justify-self:start;width:calc(100vw - 122px);margin:12px;max-height:38%}#v3.full:not(.noside) .v3props,#v3:has(.v3tools section:not([hidden])) .v3props{display:none!important}
 #v3.full .g-sel{flex-wrap:nowrap;width:max-content}.v3dock .tl.card{flex-wrap:wrap}#v3.full .v3tools,#v3.full:has(#v3props h3) .v3tools{left:12px;right:110px}}
"#;

#[cfg(test)]
mod tests {
    /// Every tool in the bottom bar shows an icon; a new command without one would be a blank square.
    #[test]
    fn every_tool_has_an_icon() {
        let page = include_str!("web.rs");
        let section = &page[page.find("fn viewer_section").unwrap()..page.find("fn item_model").unwrap()];
        for cmd in section.split("data-cmd=\\\"").skip(1).map(|s| &s[..s.find('\\').unwrap()]) {
            assert!(super::CSS.contains(&format!("[data-cmd={cmd}]{{--ic:")), "{cmd} has no icon");
        }
    }
}
