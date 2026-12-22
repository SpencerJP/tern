//! `tern mod` and `tern lfo`: the modulation matrix and drawn LFO shapes of a running synth.

use tern_engine::{LfoShape, ModTable, Point, Route};
use tern_protocol::{Command, RouteInfo, ServerMessage};

use crate::{Failure, connect};

fn percent(text: &str) -> Result<f32, String> {
    let bad = || format!("an amount is -100 to 100 percent, not `{text}`");
    let value: f32 = text.trim_end_matches('%').parse().map_err(|_| bad())?;
    if (-100.0..=100.0).contains(&value) {
        Ok(value / 100.0)
    } else {
        Err(bad())
    }
}

/// `source:parameter:percent`, as `render --mod` takes it.
pub fn parse_route(text: &str) -> Result<Route, String> {
    let parts: Vec<&str> = text.split(':').collect();
    let [src, dst, amount] = parts[..] else {
        return Err(format!("expected <source>:<id>:<percent>, got `{text}`"));
    };
    let route = Route {
        src: src.to_owned(),
        dst: dst.to_owned(),
        amount: percent(amount)?,
        bipolar: false,
        via: None,
    };
    let (_, warnings) = ModTable::build(std::slice::from_ref(&route));
    match warnings.into_iter().next() {
        Some(problem) => Err(problem),
        None => Ok(route),
    }
}

/// `x,y[,curve];...`
pub fn parse_points(text: &str) -> Result<Vec<Point>, String> {
    let bad = || format!("expected points such as 0,0;0.5,1;1,0 but got `{text}`");
    let points = text
        .split(';')
        .map(|part| {
            let numbers: Vec<f32> = part
                .split(',')
                .map(|n| n.trim().parse().map_err(|_| bad()))
                .collect::<Result<_, _>>()?;
            match numbers[..] {
                [x, y] => Ok([x, y, 0.0]),
                [x, y, curve] => Ok([x, y, curve]),
                _ => Err(bad()),
            }
        })
        .collect::<Result<Vec<_>, _>>()?;
    LfoShape::from_points(&points)?;
    Ok(points)
}

fn describe(number: usize, route: &RouteInfo) -> String {
    let mut line = format!(
        "{number}  {} -> {}  {:.0}%",
        route.src,
        route.dst,
        route.amount * 100.0
    );
    if route.bipolar {
        line += " bipolar";
    }
    if let Some(via) = &route.via {
        line += &format!(" via {via}");
    }
    line
}

pub fn matrix(
    words: &[String],
    bipolar: bool,
    via: Option<String>,
    wanted: Option<String>,
) -> Result<(), Failure> {
    let usage = || Failure::Usage("use `mod ls`, `mod add` or `mod rm`".into());
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let mut client = connect(wanted)?;
    let ServerMessage::Described { mut routes, .. } = client.request(Command::Describe)? else {
        return Err(Failure::Failed("the synth did not describe itself".into()));
    };
    // Printed only once the synth has accepted the change.
    let done;
    match words[..] {
        ["ls"] => {
            if routes.is_empty() {
                println!("no modulation routes");
            }
            for (i, route) in routes.iter().enumerate() {
                println!("{}", describe(i + 1, route));
            }
            return Ok(());
        }
        ["add", src, dst, amount] => {
            let route = RouteInfo {
                src: src.to_owned(),
                dst: dst.to_owned(),
                amount: percent(amount).map_err(Failure::Usage)?,
                bipolar,
                via,
            };
            done = format!("ok {}", describe(routes.len() + 1, &route));
            // The same source on the same parameter is changed rather than added twice.
            match routes.iter_mut().find(|r| r.src == src && r.dst == dst) {
                Some(old) => *old = route,
                None => routes.push(route),
            }
        }
        ["rm", "all"] => {
            routes.clear();
            done = "ok no routes".to_owned();
        }
        ["rm", number] => {
            let index = number
                .parse::<usize>()
                .ok()
                .and_then(|n| n.checked_sub(1))
                .filter(|i| *i < routes.len())
                .ok_or_else(|| Failure::Usage(format!("no route {number}; see `mod ls`")))?;
            done = format!("ok removed {}", describe(index + 1, &routes.remove(index)));
        }
        _ => return Err(usage()),
    }
    client.request(Command::SetRoutes { routes })?;
    println!("{done}");
    Ok(())
}

/// `fx` shows the effects in order; `fx order reverb delay` moves those to the front.
pub fn effects(operands: &[String], wanted: Option<String>) -> Result<(), Failure> {
    let usage = || Failure::Usage("expected `fx` or `fx order <name>...`".into());
    let order = match operands {
        [] => None,
        [first, rest @ ..] if first == "order" && !rest.is_empty() => Some(rest.to_vec()),
        _ => return Err(usage()),
    };
    let mut client = connect(wanted)?;
    if let Some(order) = order {
        client.request(Command::SetFxOrder { order })?;
    }
    let ServerMessage::Described {
        fx_order, params, ..
    } = client.request(Command::Describe)?
    else {
        return Err(Failure::Failed("unexpected reply".into()));
    };
    for (i, name) in fx_order.iter().enumerate() {
        let id = format!("fx.{name}.on");
        let on = params.iter().any(|p| p.id == id && p.value >= 0.5);
        println!("{} {name} {}", i + 1, if on { "on" } else { "off" });
    }
    Ok(())
}

pub fn lfo(name: &str, points: &str, wanted: Option<String>) -> Result<(), Failure> {
    let points = (points != "none")
        .then(|| parse_points(points))
        .transpose()
        .map_err(Failure::Usage)?;
    let drawn = points.is_some();
    let mut client = connect(wanted)?;
    client.request(Command::SetLfo {
        lfo: name.to_owned(),
        points,
    })?;
    if drawn {
        // Switch the LFO over, so the new shape is what plays.
        client.request(Command::Set {
            id: format!("{name}.shape"),
            value: custom_shape(name),
        })?;
        println!("ok {name} plays the drawn shape");
    } else {
        println!("ok {name} shape forgotten");
    }
    Ok(())
}

fn custom_shape(lfo: &str) -> f32 {
    let layout = tern_engine::layout();
    let param = layout.index_of(&format!("{lfo}.shape"));
    let choices = param.map_or(&[][..], |i| layout.params[i].desc.range.choices());
    choices.iter().position(|c| *c == "Custom").unwrap_or(0) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routes_and_points_are_read_from_text() {
        let route = parse_route("env2:filter1.cutoff:-40%").unwrap();
        assert_eq!((route.src.as_str(), route.amount), ("env2", -0.4));
        for bad in [
            "env2",
            "env9:osc1.level:1",
            "env2:nothing:1",
            "env2:osc1.level:200",
        ] {
            assert!(parse_route(bad).is_err(), "{bad}");
        }
        let points = parse_points("0,0;0.5,1,-0.5;1,0").unwrap();
        assert_eq!(points[1], [0.5, 1.0, -0.5]);
        for bad in ["", "0,0", "0;1", "a,b;1,1"] {
            assert!(parse_points(bad).is_err(), "{bad}");
        }
    }
}
