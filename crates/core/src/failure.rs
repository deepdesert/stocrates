//! The fixed list of failures. Each has a stable code, one plain sentence and,
//! where there is one to take, a next step. Both front ends show this wording.

use serde::{Deserialize, Serialize};

/// One failure from the fixed list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
#[error("{code}: {sentence}")]
pub struct Failure {
    pub code: String,
    pub sentence: String,
    pub next_step: Option<String>,
    /// What the failure is about, such as a file's name. It is not part of the
    /// fixed wording.
    pub detail: Option<String>,
}

impl Failure {
    fn new(code: &str, sentence: &str, next_step: Option<&str>) -> Self {
        Self {
            code: code.to_string(),
            sentence: sentence.to_string(),
            next_step: next_step.map(str::to_string),
            detail: None,
        }
    }

    fn about(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    /// No reader recognises a file, or a file holds a table its reader does not know.
    pub fn import_unrecognised_file(detail: impl Into<String>) -> Self {
        Self::new(
            "import.unrecognised_file",
            "This file is not a Schwab positions download, a Vanguard OfxDownload.csv \
             or an Empower Quicken download.",
            Some(
                "The app reads a positions CSV downloaded from Schwab, the file \
                 OfxDownload.csv downloaded from Vanguard, and the Quicken file (.qfx) \
                 that Empower gives under Transaction history.",
            ),
        )
        .about(detail)
    }

    /// Two of the files given in one import are from the same broker.
    pub fn import_two_files_one_broker(detail: impl Into<String>) -> Self {
        Self::new(
            "import.two_files_one_broker",
            "Two of these files are from the same broker.",
            Some("Import one file for each broker."),
        )
        .about(detail)
    }

    /// A file could not be opened or read.
    pub fn import_unreadable_file(detail: impl Into<String>) -> Self {
        Self::new(
            "import.unreadable_file",
            "This file could not be opened.",
            Some("Check that the file exists and can be read."),
        )
        .about(detail)
    }

    /// There is no snapshot.
    pub fn holdings_none() -> Self {
        Self::new(
            "holdings.none",
            "No holdings have been imported yet.",
            Some("Import a positions file from Schwab or from Vanguard."),
        )
    }

    /// Yahoo refuses requests. No other source gives this answer.
    pub fn prices_rate_limited() -> Self {
        Self::new(
            "prices.rate_limited",
            "Yahoo is refusing requests for now.",
            Some(
                "Wait and try again. If the first request of a look is still refused an \
                 hour later, look for a newer app version.",
            ),
        )
    }

    /// No source knows a symbol, as written or with `-` in place of `/` and `.`.
    pub fn prices_not_found() -> Self {
        Self::new(
            "prices.not_found",
            "No source of prices knows this symbol.",
            Some(
                "Check the symbol in the broker file. The holding is valued from its \
                 broker file and has no change figures.",
            ),
        )
    }

    /// The sources that are switched on cannot be reached.
    pub fn prices_network() -> Self {
        Self::new(
            "prices.network",
            "No source of prices could be reached.",
            Some("Check the connection and try again."),
        )
    }

    /// The reply of a source cannot be read.
    pub fn prices_unreadable() -> Self {
        Self::new(
            "prices.unreadable",
            "The reply about this symbol could not be read.",
            Some("Check for a newer app version."),
        )
    }

    /// The source does not accept the key, or the key cannot be read.
    pub fn prices_key_refused() -> Self {
        Self::new(
            "prices.key_refused",
            "The Tiingo key does not work.",
            Some("Enter it again in Settings, under Data Sources."),
        )
    }

    /// The source gives no more for this key until later.
    pub fn prices_used_up() -> Self {
        Self::new(
            "prices.used_up",
            "The requests that your Tiingo key allows for now are used up.",
            Some("A later look asks for this holding again."),
        )
    }

    /// The source is switched off.
    pub fn prices_switched_off() -> Self {
        Self::new(
            "prices.switched_off",
            "The source of these prices is switched off.",
            Some("Switch it on in Settings, under Data Sources."),
        )
    }

    /// A file of the app's own could not be read or written.
    pub fn storage(detail: impl Into<String>) -> Self {
        Self::new(
            "storage.unavailable",
            "The app could not read or write one of its own files.",
            Some("Check that the app's folder can be written to."),
        )
        .about(detail)
    }

    /// The investor cancelled.
    pub fn cancelled() -> Self {
        Self::new("cancelled", "The look was cancelled.", None)
    }
}

/// A failure that came with a result. A notice about one symbol is shown beside
/// that symbol's row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Notice {
    pub failure: Failure,
    pub symbol: Option<String>,
}

impl Notice {
    pub fn general(failure: Failure) -> Self {
        Self {
            failure,
            symbol: None,
        }
    }

    pub fn for_symbol(failure: Failure, symbol: impl Into<String>) -> Self {
        Self {
            failure,
            symbol: Some(symbol.into()),
        }
    }
}
