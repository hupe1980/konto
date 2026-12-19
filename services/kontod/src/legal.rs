//! The operator's legal texts for the Kundenportal: the imprint [DDG § 5], the privacy notice
//! [DSGVO Art. 13] and the accessibility statement [BFSG § 14 with Anlage 3 Nr. 1].
//!
//! The operator writes them as plain text files in `KONTO_LEGAL`; konto shows them as text,
//! never as markup, and adds only what is the same for every operator: the market-surveillance
//! authority the accessibility statement must name, linked to its own contact page.

use axum::Json;
use axum::extract::State;
use serde_json::{Value, json};

use crate::state::AppState;

/// The largest text read.
pub const MAX: u64 = 64 * 1024;

/// The three texts: file name, JSON key and German name.
pub const TEXTS: [(&str, &str, &str); 3] = [
    (
        "impressum.txt",
        "imprint",
        "Anbieterkennzeichnung (Impressum)",
    ),
    ("datenschutz.txt", "privacy", "Datenschutzerklärung"),
    (
        "barrierefreiheit.txt",
        "accessibility",
        "Erklärung zur Barrierefreiheit",
    ),
];

/// The market-surveillance authority for the accessibility of services in Germany.
pub const AUTHORITY: (&str, &str) = (
    "Marktüberwachungsstelle der Länder für die Barrierefreiheit von Produkten und Dienstleistungen (MLBF AöR), Magdeburg",
    "https://www.mlbf-barrierefrei.de/Kontakt/",
);

async fn text(state: &AppState, file: &str) -> Option<String> {
    let path = state.legal.as_ref()?.join(file);
    let size = tokio::fs::metadata(&path).await.ok()?.len();
    if size > MAX {
        return None;
    }
    let text = tokio::fs::read_to_string(&path).await.ok()?;
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

/// `GET /v1/legal`: the operator's texts, `null` where one is missing, and the authority.
pub(crate) async fn read(State(state): State<AppState>) -> Json<Value> {
    let mut out = json!({
        "authority": { "name": AUTHORITY.0, "url": AUTHORITY.1 },
    });
    for (file, key, _) in TEXTS {
        out[key] = json!(text(&state, file).await);
    }
    Json(out)
}

/// One warning per missing text, while kontod serves the portal.
pub async fn warnings(state: &AppState) -> Vec<String> {
    if state.portal.is_none() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for (file, _, name) in TEXTS {
        if text(state, file).await.is_none() {
            out.push(match &state.legal {
                None => format!(
                    "Das Kundenportal zeigt keine {name}: KONTO_LEGAL nennt kein Verzeichnis mit {file}."
                ),
                Some(dir) => format!(
                    "Das Kundenportal zeigt keine {name}: {} fehlt, ist leer oder größer als {MAX} Bytes.",
                    dir.join(file).display()
                ),
            });
        }
    }
    out
}
