//! `java.util.OptionalDouble`.

use super::optional_int::optional_number;
use super::{JString, Object, Throwable};

optional_number!(OptionalDouble, f64, get_as_double, "getAsDouble");
