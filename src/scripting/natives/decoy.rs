use mlua::{Error, Function, Lua, Value};

use super::vectors::Vector;
use crate::{
    hash::rage_hash,
    server::{DecoyAction, DecoyAnim, DecoyChange, DecoyPose, DecoyWeapon, ScriptWorld, in_world},
};

const LONGEST: f64 = 3_600_000.0;
const CONTROLLED: [&str; 16] = [
    "faceTo",
    "setHeading",
    "walkTo",
    "runTo",
    "setCoords",
    "playAnim",
    "playScenario",
    "handsUp",
    "cower",
    "reload",
    "aimAt",
    "shootAt",
    "setWeapon",
    "setStealth",
    "copyLook",
    "setModel",
];
const DRESSED: [&str; 2] = ["setClothes", "setProp"];

pub(super) fn names() -> impl Iterator<Item = &'static str> {
    DecoyAction::names().chain(CONTROLLED).chain(DRESSED)
}

struct Arguments<'a> {
    values: std::slice::Iter<'a, Value>,
}

type Parsed<T> = Result<T, String>;

impl Arguments<'_> {
    fn number(&mut self, name: &str) -> Parsed<Option<f64>> {
        match self.values.next() {
            None | Some(Value::Nil) => Ok(None),
            Some(Value::Integer(value)) => Ok(Some(*value as f64)),
            Some(Value::Number(value)) if value.is_finite() => Ok(Some(*value)),
            Some(_) => Err(format!("{name} must be a number")),
        }
    }

    fn needed(&mut self, name: &str) -> Parsed<f64> {
        self.number(name)?
            .ok_or_else(|| format!("{name} is missing"))
    }

    fn within<T: TryFrom<i64>>(&mut self, name: &str, most: i64) -> Parsed<Option<T>> {
        let Some(value) = self.number(name)? else {
            return Ok(None);
        };
        Some(value)
            .filter(|value| value.fract() == 0.0 && (0.0..=most as f64).contains(value))
            .and_then(|value| T::try_from(value as i64).ok())
            .map(Some)
            .ok_or_else(|| format!("{name} must be a whole number from 0 to {most}"))
    }

    fn millis(&mut self) -> Parsed<Option<u32>> {
        let Some(value) = self.number("duration")? else {
            return Ok(None);
        };
        if value < 0.0 {
            return Ok(None);
        }
        if value < 1.0 || value > LONGEST {
            return Err(format!("duration must be from 1 to {LONGEST} milliseconds"));
        }
        Ok(Some(value as u32))
    }

    fn place(&mut self) -> Parsed<[f32; 3]> {
        let vector = self
            .values
            .as_slice()
            .first()
            .and_then(Value::as_userdata)
            .and_then(Vector::read);
        let place = if let Some(vector) = vector {
            self.values.next();
            <[f32; 3]>::try_from(vector.components().collect::<Vec<_>>())
                .map_err(|_| "the place needs x, y and z")?
        } else {
            [
                self.needed("x")? as f32,
                self.needed("y")? as f32,
                self.needed("z")? as f32,
            ]
        };
        if !in_world(place) {
            return Err("the coordinates are outside the world".into());
        }
        Ok(place)
    }

    fn text(&mut self, name: &str) -> Parsed<String> {
        match self.values.next() {
            Some(Value::String(text)) => Ok(text.to_string_lossy()),
            _ => Err(format!("{name} must be a text")),
        }
    }

    fn hash(&mut self, name: &str) -> Parsed<Option<u32>> {
        match self.values.next() {
            None | Some(Value::Nil) => Ok(None),
            Some(Value::Integer(hash)) => Ok(Some(*hash as u32)),
            Some(Value::Number(hash)) if hash.fract() == 0.0 => Ok(Some(*hash as i64 as u32)),
            Some(Value::String(text)) if text.as_bytes().is_empty() => Ok(None),
            Some(Value::String(text)) => Ok(Some(hash_of(&text.to_string_lossy()))),
            Some(_) => Err(format!("{name} must be a name or a hash")),
        }
    }

    fn needed_hash(&mut self, name: &str) -> Parsed<u32> {
        self.hash(name)?.ok_or_else(|| format!("{name} is missing"))
    }
}

fn hash_of(text: &str) -> u32 {
    rage_hash(text.to_ascii_lowercase().bytes())
}

fn parse(name: &str, values: &[Value]) -> Parsed<DecoyAction> {
    if let Some(action) = DecoyAction::named(name) {
        return Ok(action);
    }
    let mut arguments = Arguments {
        values: values.iter(),
    };
    let arguments = &mut arguments;
    Ok(match name {
        "faceTo" => DecoyAction::Face(arguments.place()?),
        "setHeading" => DecoyAction::Heading(arguments.needed("heading")? as f32),
        "walkTo" => DecoyAction::WalkTo(arguments.place()?),
        "runTo" => DecoyAction::RunTo(arguments.place()?),
        "setCoords" => DecoyAction::Move(arguments.place()?),
        "playAnim" => {
            let dictionary = hash_of(&arguments.text("the animation dictionary")?);
            let clip = hash_of(&arguments.text("the animation name")?);
            let millis = arguments.millis()?;
            let flags = arguments.within("flags", (1 << 31) - 1)?.unwrap_or(1);
            let mut number =
                |name, usual: f64| Ok::<_, String>(arguments.number(name)?.unwrap_or(usual) as f32);
            let anim = DecoyAnim {
                dictionary,
                clip,
                flags,
                blend_in: number("blendIn", 8.0)?,
                blend_out: number("blendOut", 8.0)?,
                start: number("start", 0.0)?,
            };
            DecoyAction::Pose(DecoyPose::Anim(anim), millis)
        }
        "playScenario" => {
            let scenario = arguments.text("the scenario name")?;
            let pose = DecoyPose::scenario(&scenario)
                .ok_or_else(|| format!("the scenario {scenario} is not supported"))?;
            DecoyAction::Pose(pose, arguments.millis()?)
        }
        "handsUp" => DecoyAction::Pose(DecoyPose::HandsUp, arguments.millis()?),
        "cower" => DecoyAction::Pose(DecoyPose::Cower, arguments.millis()?),
        "reload" => DecoyAction::Pose(DecoyPose::Reload, None),
        "aimAt" => {
            let place = arguments.place()?;
            DecoyAction::Pose(DecoyPose::Aim(place), arguments.millis()?)
        }
        "shootAt" => {
            let place = arguments.place()?;
            DecoyAction::Pose(DecoyPose::Shoot(place), arguments.millis()?)
        }
        "setWeapon" => {
            let hash = arguments.needed_hash("the weapon")?;
            let weapon =
                DecoyWeapon::known(hash).ok_or("this weapon does not exist or is not supported")?;
            DecoyAction::Change(DecoyChange::Weapon(weapon))
        }
        "setStealth" => {
            let on = matches!(arguments.values.next(), Some(Value::Boolean(true)));
            DecoyAction::Change(DecoyChange::Stealth(on))
        }
        "copyLook" => {
            let player = match arguments.values.as_slice().first() {
                Some(Value::String(text)) => text.to_string_lossy().parse().ok(),
                _ => arguments.within("player", u16::MAX.into())?,
            };
            DecoyAction::Change(DecoyChange::Look(player.ok_or("player is missing")?))
        }
        "setModel" => DecoyAction::Change(DecoyChange::Model(arguments.needed_hash("the model")?)),
        "setClothes" => DecoyAction::Change(DecoyChange::Clothes {
            slot: arguments
                .within("component", 11)?
                .ok_or("component is missing")?,
            drawable: arguments
                .within("drawable", 255)?
                .ok_or("drawable is missing")?,
            texture: arguments.within("texture", 31)?.unwrap_or(0),
            collection: arguments.hash("collection")?.unwrap_or(0),
        }),
        "setProp" => {
            let slot = arguments.within("prop", 6)?.ok_or("prop is missing")?;
            let removed = matches!(
                arguments.values.as_slice().first(),
                Some(Value::Integer(-1) | Value::Nil) | None
            );
            let prop = if removed {
                None
            } else {
                let drawable = arguments.within("drawable", 254)?.unwrap_or(0);
                let texture = arguments.within("texture", 254)?.unwrap_or(0);
                Some((drawable, texture))
            };
            DecoyAction::Change(DecoyChange::Prop {
                slot,
                prop,
                collection: arguments.hash("collection")?.unwrap_or(0),
            })
        }
        _ => return Err("this action does not exist".into()),
    })
}

pub(super) fn control(
    lua: &Lua,
    world: ScriptWorld,
    player: u16,
    decoy: u16,
) -> mlua::Result<Function> {
    lua.create_function(
        move |lua, (request, values): (String, mlua::Variadic<Value>)| {
            let answer = match request.as_str() {
                "result" => world.decoy_answer(player, decoy).map(|answer| {
                    answer.map_or(Value::Boolean(false), |done| Value::Integer(done.into()))
                }),
                "coords" => world
                    .decoy_coords(player, decoy)
                    .map(|place| match place {
                        Some(place) => lua.create_sequence_from(place).map(Value::Table),
                        None => Ok(Value::Boolean(false)),
                    })
                    .transpose()?,
                name => {
                    let action = parse(name, &values)
                        .map_err(|error| Error::runtime(format!("decoy {name}: {error}")))?;
                    world.ask_decoy(player, decoy, action).map(Value::Boolean)
                }
            };
            Ok(answer.unwrap_or(Value::Nil))
        },
    )
}
