//! The reference core of depots' partial conversion, written by hand
//! (docs/partial.md): what the model fills in 5B, with the structs and
//! signatures the rules write for `convert --partial` with
//! `../rustport-partial.toml`. Tests put this file over the skeleton's
//! `core/src/depots.rs` and run `compare --partial`.

use crate::py;
use crate::thrown::Exception;

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Stop {
    pub name: String,
    pub at: Point,
    pub weight: i64,
}

/// `json.dumps` writes a NamedTuple as a list of its fields.
impl serde::Serialize for Stop {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeTuple;
        let mut items = s.serialize_tuple(3)?;
        items.serialize_element(&self.name)?;
        items.serialize_element(&self.at)?;
        items.serialize_element(&self.weight)?;
        items.end()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Assignment {
    pub stop: i64,
    pub depot: i64,
    pub d2: f64,
}

/// `json.dumps` writes a NamedTuple as a list of its fields.
impl serde::Serialize for Assignment {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeTuple;
        let mut items = s.serialize_tuple(3)?;
        items.serialize_element(&self.stop)?;
        items.serialize_element(&self.depot)?;
        items.serialize_element(&self.d2)?;
        items.end()
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Plan {
    pub depots: Vec<Point>,
    pub stops: Vec<Stop>,
}

impl Point {
    pub fn new(x: f64, y: f64) -> Self {
        Point { x, y }
    }

    pub fn dist2(&self, other: &Point) -> f64 {
        let dx = self.x - other.x;
        let dy = self.y - other.y;
        dx * dx + dy * dy
    }

    /// `abs(x) + abs(y)` of two floats (an int field never reaches the
    /// core).
    pub fn manhattan(&self) -> py::Num {
        py::Num::Float(self.x.abs() + self.y.abs())
    }

    pub fn parse(text: &str) -> Result<Point, Exception> {
        let parts: Vec<&str> = text.split(',').collect();
        if parts.len() != 2 {
            return Err(Exception::Error(py::PyErr::value_error(format!(
                "좌표는 x,y 꼴이어야 합니다: {text}"
            ))));
        }
        let x = py::float_parse(parts[0]).map_err(Exception::Error)?;
        let y = py::float_parse(parts[1]).map_err(Exception::Error)?;
        Ok(Point::new(x, y))
    }

    pub fn origin() -> Point {
        Point::new(0.0, 0.0)
    }
}

impl Stop {
    pub fn new(name: String, at: Point, weight: i64) -> Self {
        Stop { name, at, weight }
    }
}

impl Assignment {
    pub fn new(stop: i64, depot: i64, d2: f64) -> Self {
        Assignment { stop, depot, d2 }
    }
}

/// Each stop's nearest depot, the first one on a tie (`Plan.assign` of
/// these depots and stops). Python indexes `depots[0]` first: no depot is
/// its IndexError, a panic here (the call goes back to Python).
fn nearest(depots: &[Point], stops: &[Stop]) -> Vec<Assignment> {
    let mut out = Vec::with_capacity(stops.len());
    for (i, stop) in stops.iter().enumerate() {
        let mut best = 0;
        let mut best_d2 = stop.at.dist2(&depots[0]);
        for (j, depot) in depots.iter().enumerate().skip(1) {
            let d2 = stop.at.dist2(depot);
            if d2 < best_d2 {
                best = j;
                best_d2 = d2;
            }
        }
        out.push(Assignment::new(i as i64, best as i64, best_d2));
    }
    out
}

impl Plan {
    pub fn new(depots: Vec<Point>, stops: Option<Vec<Stop>>) -> Self {
        Plan {
            depots,
            stops: stops.unwrap_or_default(),
        }
    }

    pub fn assign(&self) -> Vec<Assignment> {
        nearest(&self.depots, &self.stops)
    }

    pub fn cost(&self) -> f64 {
        let mut total = 0.0;
        for a in self.assign() {
            total += a.d2 * self.stops[a.stop as usize].weight as f64;
        }
        total
    }

    pub fn refine(&self, rounds: i64) -> Result<Plan, Exception> {
        if rounds < 0 {
            return Err(Exception::Error(py::PyErr::value_error(
                "rounds는 0 이상이어야 합니다",
            )));
        }
        let mut depots = self.depots.clone();
        for _ in 0..rounds {
            let n = depots.len();
            let mut sx = vec![0.0; n];
            let mut sy = vec![0.0; n];
            let mut sw = vec![0i64; n];
            for a in nearest(&depots, &self.stops) {
                let stop = &self.stops[a.stop as usize];
                let j = a.depot as usize;
                sx[j] += stop.at.x * stop.weight as f64;
                sy[j] += stop.at.y * stop.weight as f64;
                sw[j] += stop.weight;
            }
            let moved: Vec<Point> = (0..n)
                .map(|j| {
                    if sw[j] == 0 {
                        depots[j].clone()
                    } else {
                        Point::new(sx[j] / sw[j] as f64, sy[j] / sw[j] as f64)
                    }
                })
                .collect();
            if moved == depots {
                break;
            }
            depots = moved;
        }
        Ok(Plan::new(depots, Some(self.stops.clone())))
    }
}
