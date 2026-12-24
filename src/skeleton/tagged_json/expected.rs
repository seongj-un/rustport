// What the rules write for unions told apart by a boolean or a number
// (`src/skeleton/tests.rs`).

#[derive(Debug, Clone, PartialEq)]
pub enum Result2<T> {
    True {
        value: T,
    },
    False {
        why_not: String,
    },
}

impl<T> Result2<T> {
    /// `.ok` of the TypeScript value.
    pub fn ok(&self) -> bool {
        match self {
            Result2::True { .. } => true,
            Result2::False { .. } => false,
        }
    }
}

/// As the TypeScript value: `ok` is no string, which serde's own tags are.
impl<T: serde::Serialize> serde::Serialize for Result2<T> {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let mut object = s.serialize_map(None)?;
        match self {
            Result2::True { value: f0 } => {
                object.serialize_entry("ok", &true)?;
                object.serialize_entry("value", f0)?;
            }
            Result2::False { why_not: f0 } => {
                object.serialize_entry("ok", &false)?;
                object.serialize_entry("whyNot", f0)?;
            }
        }
        object.end()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Reply {
    V200 {
        body: String,
    },
    V301 {
        body: String,
        to: Option<String>,
    },
    Minus1 {
        body: String,
        to: Option<String>,
    },
    V1Point5 {
        body: String,
    },
}

impl Reply {
    /// `.status` of the TypeScript value.
    pub fn status(&self) -> f64 {
        match self {
            Reply::V200 { .. } => 200.0,
            Reply::V301 { .. } => 301.0,
            Reply::Minus1 { .. } => -1.0,
            Reply::V1Point5 { .. } => 1.5,
        }
    }

    /// `.body` (every variant has it).
    pub fn body(&self) -> String {
        match self {
            Reply::V200 { body, .. }
            | Reply::V301 { body, .. }
            | Reply::Minus1 { body, .. }
            | Reply::V1Point5 { body, .. } => body.clone(),
        }
    }
}

/// As the TypeScript value: `status` is no string, which serde's own tags are.
impl serde::Serialize for Reply {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let mut object = s.serialize_map(None)?;
        match self {
            Reply::V200 { body: f0 } => {
                object.serialize_entry("status", &200.0)?;
                object.serialize_entry("body", f0)?;
            }
            Reply::V301 { body: f0, to: f1 } => {
                object.serialize_entry("status", &301.0)?;
                object.serialize_entry("body", f0)?;
                object.serialize_entry("to", f1)?;
            }
            Reply::Minus1 { body: f0, to: f1 } => {
                object.serialize_entry("status", &-1.0)?;
                object.serialize_entry("body", f0)?;
                object.serialize_entry("to", f1)?;
            }
            Reply::V1Point5 { body: f0 } => {
                object.serialize_entry("status", &1.5)?;
                object.serialize_entry("body", f0)?;
            }
        }
        object.end()
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Found {
    pub object: String,
    pub found: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub s: Option<String>,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Missing {
    pub found: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Lookup {
    True {
        object: String,
        s: Option<String>,
    },
    False,
}

impl Lookup {
    /// `.found` of the TypeScript value.
    pub fn found(&self) -> bool {
        match self {
            Lookup::True { .. } => true,
            Lookup::False { .. } => false,
        }
    }
}

/// As the TypeScript value: `found` is no string, which serde's own tags are.
impl serde::Serialize for Lookup {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let mut object = s.serialize_map(None)?;
        match self {
            Lookup::True { object: f0, s: f1 } => {
                object.serialize_entry("object", f0)?;
                object.serialize_entry("found", &true)?;
                if f1.is_some() {
                    object.serialize_entry("s", f1)?;
                }
            }
            Lookup::False => {
                object.serialize_entry("found", &false)?;
            }
        }
        object.end()
    }
}
