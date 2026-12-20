use serde::{Serialize, Serializer};

#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("Base de données : {0}")]
    Db(#[from] rusqlite::Error),
    #[error("Entrée/sortie : {0}")]
    Io(#[from] std::io::Error),
    #[error("Réseau : {0}")]
    Http(#[from] reqwest::Error),
    #[error("JSON : {0}")]
    Json(#[from] serde_json::Error),
    #[error("CSV : {0}")]
    Csv(#[from] csv::Error),
    #[error("Coffre-fort Windows : {0}")]
    Secret(String),
    #[error("{0}")]
    Msg(String),
    #[error("Non disponible : {0}")]
    Unavailable(String),
}

impl AppError {
    pub fn msg(s: impl Into<String>) -> Self {
        AppError::Msg(s.into())
    }
}

impl Serialize for AppError {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.to_string())
    }
}

pub type AppResult<T> = Result<T, AppError>;
