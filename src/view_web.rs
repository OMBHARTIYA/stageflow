//! Milestone 26: "View a model" on the projects page: any IFC or glTF file in the
//! 3D viewer on its own, chosen in the browser (`stageflow view` does the same from
//! the command line). An uploaded file is read straight from memory and the model
//! stays there until another one is opened or the program stops: nothing is written.

use std::path::Path;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Multipart, State};
use axum::http::{header, StatusCode};
use axum::response::{Html, IntoResponse, Redirect, Response};

use crate::setup_web::{err_box, ext_ok, shell, MODEL_EXT};
use crate::web::AppState;

/// The model looked at now: its page and, for shapes other than boxes, its triangles.
pub struct Viewed {
    pub name: String,
    pub page: String,
    pub bin: Option<Bytes>,
}

/// What the form gave: an uploaded file, or a path on this computer.
#[derive(Default)]
struct Given {
    upload: Option<(String, Bytes)>,
    path: String,
}

/// GET /view : choose a model
pub async fn form(State(st): State<Arc<AppState>>) -> Html<String> {
    form_page(&st, "")
}

fn form_page(st: &AppState, err: &str) -> Html<String> {
    use crate::chart::esc;
    let now = match st.viewed() {
        Some(v) => format!("<p class=\"sub\">Open now: <a href=\"/view/model\">{}</a></p>", esc(&v.name)),
        None => String::new(),
    };
    let accept = MODEL_EXT.iter().map(|e| format!(".{e}")).collect::<Vec<_>>().join(",");
    let body = format!(
        "{err}<p class=\"sub\">See any model in 3D with the properties of each part. No other files are needed, and nothing is saved: \
         the model is forgotten when stageflow stops.</p>{now}\
         <form method=\"post\" action=\"/view\" enctype=\"multipart/form-data\" class=\"wiz\" onsubmit=\"const b=this.querySelector('button');b.textContent='Reading the model…';setTimeout(()=>b.disabled=true)\">\
         <div class=\"card\"><label class=\"fl\">Choose an IFC (.ifc) or glTF (.glb, .gltf) file <input type=\"file\" name=\"model\" accept=\"{accept}\"></label>\
         <label class=\"fl\">or a path on this computer <input type=\"text\" name=\"path\" placeholder=\"C:\\folder\\file.ifc\"></label></div>\
         <p><button type=\"submit\">Show the model</button></p>\
         <p class=\"cs\">A large model can take a while. To colour a model by progress, make a <a href=\"/setup\">new project</a> instead.</p></form>",
        err = err_box(err),
    );
    shell("View a model", 0, &body)
}

/// POST /view : read the chosen model, then show it
pub async fn open(State(st): State<Arc<AppState>>, mut form: Multipart) -> Response {
    let mut given = Given::default();
    let received: Result<(), String> = async {
        let stopped = |e: axum::extract::multipart::MultipartError| format!("the upload stopped: {e}");
        while let Some(field) = form.next_field().await.map_err(stopped)? {
            match (field.name().unwrap_or("").to_string().as_str(), field.file_name().map(str::to_string)) {
                ("model", Some(f)) if !f.is_empty() => given.upload = Some((f, field.bytes().await.map_err(stopped)?)),
                ("path", _) => given.path = field.text().await.map_err(stopped)?,
                _ => {}
            }
        }
        Ok(())
    }
    .await;
    let viewed = match received {
        Ok(()) => tokio::task::spawn_blocking(move || read(given)).await.unwrap_or_else(|_| Err("this model could not be read: the file is not built as expected".into())),
        Err(e) => Err(e),
    };
    match viewed {
        Ok(v) => {
            st.set_viewed(v);
            Redirect::to("/view/model").into_response()
        }
        Err(e) => form_page(&st, &e).into_response(),
    }
}

fn read(given: Given) -> Result<Viewed, String> {
    let typed = given.path.trim().trim_matches('"').trim();
    let given_name = given.upload.as_ref().map(|u| u.0.as_str()).unwrap_or(typed);
    if given_name.is_empty() {
        return Err("choose a model file first".into());
    }
    let name = Path::new(given_name).file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
    if !ext_ok(&name, MODEL_EXT) {
        return Err(format!("{name}: only .{} files can be shown. From Revit or another tool, export the model to IFC", MODEL_EXT.join(", .")));
    }
    let model = match &given.upload {
        Some((_, bytes)) => crate::ifc::model_from_bytes(Path::new(&name), bytes, None),
        None if !Path::new(typed).is_file() => return Err(format!("{typed}: no such file on this computer")),
        None => crate::ifc::read_model(Path::new(typed)),
    }
    .map_err(|e| format!("{name}: {e}"))?;
    if model.elements.is_empty() {
        return Err(format!("{name}: no part with a shape that can be drawn was found in it"));
    }
    let page = crate::web::model_page(&name, &model, "<a class=\"reset\" href=\"/view\">Another model</a> <a class=\"reset\" href=\"/projects\">Projects</a>").map_err(|e| e.to_string())?;
    let bin = model.elements.iter().any(|e| e.mesh.is_some()).then(|| Bytes::from(crate::gltf::mesh_bin(&model, &model.meshes)));
    Ok(Viewed { name, page, bin })
}

/// GET /view/model : the viewer page
pub async fn page(State(st): State<Arc<AppState>>) -> Response {
    match st.viewed() {
        Some(v) => ([(header::CACHE_CONTROL, "no-store")], Html(v.page.clone())).into_response(),
        None => Redirect::to("/view").into_response(),
    }
}

/// GET /view/model.bin : its triangles
pub async fn bin(State(st): State<Arc<AppState>>) -> Response {
    match st.viewed().and_then(|v| v.bin.clone()) {
        Some(b) => ([(header::CONTENT_TYPE, "application/octet-stream"), (header::CACHE_CONTROL, "no-store")], b).into_response(),
        None => (StatusCode::NOT_FOUND, "the model has only boxes").into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn up(name: &str, bytes: &[u8]) -> Given {
        Given { upload: Some((name.into(), Bytes::copy_from_slice(bytes))), path: String::new() }
    }

    #[test]
    fn a_wrong_file_is_refused_with_a_reason() {
        let why = |g: Given| read(g).err().unwrap();
        assert!(why(Given::default()).contains("choose a model"));
        assert!(why(up("tower.rvt", b"x")).contains("export the model to IFC"));
        assert!(why(Given { path: "\"C:\\nowhere\\a.ifc\"".into(), upload: None }).contains("no such file"));
        assert!(read(up("notes.ifc", b"just some text")).is_err());
        assert!(read(up("notes.glb", b"glTF")).is_err());
        assert!(why(up("notes.glb", b"just some text")).contains("not a glTF file"));
        // an uploaded .gltf comes without the .bin file it points to
        let parts = br#"{"asset":{"version":"2.0"},"buffers":[{"uri":"shape.bin","byteLength":4}]}"#;
        assert!(why(up("scene.gltf", parts)).contains("path"), "it says to give the path instead");
    }
}
