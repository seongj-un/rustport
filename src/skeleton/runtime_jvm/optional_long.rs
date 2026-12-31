//! `java.util.OptionalLong`.

use super::optional_int::optional_number;
use super::{JString, Object, Throwable};

optional_number!(OptionalLong, i64, get_as_long, "getAsLong");
