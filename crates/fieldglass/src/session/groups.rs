//! A GRIB file's messages grouped into hypercubes (#2292).
//!
//! A GRIB file is a flat list of messages, and a forecast file holds the same
//! parameter many times: temperature at 41 pressure levels, wind at a dozen
//! heights, every member of an ensemble. [`Session::message_groups`] puts the
//! messages that differ only in their level, forecast step, ensemble member
//! or reference time into one group, so a host lists one row per parameter
//! and level type and steps through the rest with sliders, as cfgrib and
//! xarray present GRIB. The rule lives here once, and every host reads it
//! through `Session`.
//!
//! **What keeps two messages apart** is every code below, compared as the
//! message writes it, never a name a table gives it:
//!
//! | | GRIB2 | GRIB1 |
//! |---|---|---|
//! | who wrote it | §1 center and sub-center, and the generating process (§4 octets 12 and 14) | PDS center, sub-center and generating process (octets 5, 26, 6) |
//! | what kind of data | §1 production status, type of data and significance of the reference time (octets 20, 21, 12) | the time-range indicator (octet 21) |
//! | the parameter | discipline, category and number; for a local category or number, the local tables version (§1 octet 11) | table version and parameter (octets 4 and 9) |
//! | the level type | both fixed surface types (a layer is not a level) | the level type (octet 10) |
//! | the product | the product template, and the octets of it the reader does not read into fields: a probability's type and limits, a percentile, a spatial process, a constituent | the PDS extension from octet 29, with the ensemble member's octets cleared |
//! | the ensemble | the type of ensemble forecast (Code Table 4.6) of a member, the derived forecast (Code Table 4.7) of a mean or spread | as the extension states it |
//! | the time | the forecast time's unit, and each statistical process with its unit, length and increment | the time unit; P2 − P1 for a statistic over P1 to P2 (codes 2 to 5); P2 for any other code but 0, 1 and 10; N (octets 22-23) |
//! | the grid | every octet of §3 after its header | the GDS as parsed, or the predefined grid number |
//!
//! **What varies inside a group** are its dimensions, each only when it has
//! more than one value: the ensemble member, the reference time, the
//! forecast step and the level, in that order, cfgrib's (`number`, `time`,
//! `step`, then the level). A group is not always full: a cell no message
//! fills is not listed, and nothing is made up for it.
//!
//! **Nothing is merged on a guess.** A message whose parameter, level type,
//! level, time unit, statistical process or grid is coded missing, or that
//! the reader cannot read far enough to say, is a group of its own and says
//! why. So is a message that would land on a cell another message of its
//! group already holds: two messages the codes above cannot tell apart are
//! listed separately rather than one hidden behind the other.
//!
//! Built from what the scan read: nothing is decoded.

#[cfg(any(feature = "grib1", feature = "grib2"))]
use std::collections::HashMap;

use super::{Session, wrong_addressing};
use crate::api::{Addressing, api_type};
use crate::error::Error;

api_type! {
    /// Messages of one GRIB file that differ only in their level, forecast
    /// step, ensemble member or reference time: one parameter at one level
    /// type, which a host lists as one row and steps through with sliders
    /// (#2292). [`crate::Session::message_groups`] lists them.
    ///
    /// The messages are [`cells`](Self::cells), each a message index a host
    /// decodes as it does any other. A message that cannot be grouped is a
    /// group of one, with [`not_grouped`](Self::not_grouped) saying why.
    #[serde(rename_all = "camelCase")]
    #[cfg_attr(feature = "schema", schemars(rename_all = "camelCase"))]
    pub struct MessageGroup {
        /// Names the group among the file's groups, for a host to keep in a
        /// saved view: 16 hex digits worked out from the codes its messages
        /// share, followed for a group of one that is not grouped by `-` and
        /// its message's index. Two groups of one listing never share it, and
        /// the same file gives the same ids in every session of this version.
        /// A later version may work them out differently, so a host that
        /// finds no group by a saved id falls back to the message it saved.
        pub id: String,
        /// The group as a list shows it: the parameter, then the level (its
        /// type when the level is a dimension, else the one level), then
        /// whatever else keeps it apart from a group with the same two, such
        /// as `Positively perturbed forecast`, `probability above 0.254`,
        /// the one member, `0–24h accum`, or `grid 2` where groups that
        /// read alike are on different grids, joined by ` · `. Worded for
        /// display; it may be reworded.
        pub label: String,
        /// The parameter's name, as [`crate::MessageInfo::parameter`] gives
        /// it for every message of the group.
        pub parameter: Option<String>,
        /// The parameter's short name, as
        /// [`crate::MessageInfo::abbreviation`] gives it.
        pub abbreviation: Option<String>,
        /// The parameter's units, as [`crate::MessageInfo::units`] gives them.
        pub units: Option<String>,
        /// The level type, as [`crate::MessageInfo::level_type`] gives it for
        /// every message of the group.
        pub level_type: Option<String>,
        /// What varies across the group, each with two or more values, in
        /// the order member, reference time, forecast, level, leaving out any
        /// that does not vary. Empty for a group of one message.
        pub dimensions: Vec<GroupDimension>,
        /// What every message of the group shares, among the four: each with
        /// its one value, in the same order. A message that states no level
        /// (a surface, or the whole atmosphere) or names no ensemble member
        /// has no level or member here or in `dimensions`.
        pub fixed: Vec<GroupDimension>,
        /// One per message of the group, in the order of their positions:
        /// along the first dimension, then the second, and so on. Only the
        /// cells a message fills are listed.
        pub cells: Vec<GroupCell>,
        /// Why the group's one message was not grouped with others, or `None`
        /// for a group the rule formed, of any size. Worded for display; it
        /// may be reworded.
        pub not_grouped: Option<String>,
    }

    /// One of the four ways the messages of a [`MessageGroup`] can differ.
    ///
    /// A host should keep a fallback, since a later release may add a kind.
    #[derive(Eq, Copy, Hash)]
    #[serde(rename_all = "snake_case")]
    pub enum GroupDimensionKind {
        /// The ensemble member (the perturbation number).
        Member,
        /// The reference time (the analysis time of the run).
        ReferenceTime,
        /// The forecast step, or the period of a statistic.
        Forecast,
        /// The level, or the layer.
        Level,
    }

    /// The values a [`MessageGroup`] holds along one dimension, in order.
    #[serde(rename_all = "camelCase")]
    #[cfg_attr(feature = "schema", schemars(rename_all = "camelCase"))]
    pub struct GroupDimension {
        /// Which dimension.
        pub kind: GroupDimensionKind,
        /// Its values, in order: members by number, reference times from the
        /// earliest, forecasts by where they end, and levels by value, from
        /// the highest pressure on a pressure level (as cfgrib orders them)
        /// and from the lowest value on any other.
        pub values: Vec<GroupValue>,
    }

    /// One value along a [`GroupDimension`].
    #[serde(rename_all = "camelCase")]
    #[cfg_attr(feature = "schema", schemars(rename_all = "camelCase"))]
    pub struct GroupValue {
        /// The value as a slider shows it: `member 7`, `2026-12-16 00:00
        /// UTC`, `+24h` or `18–24h accum` as
        /// [`crate::MessageInfo::forecast`] words it, `850 hPa`. Worded for
        /// display; it may be reworded.
        pub label: String,
        /// The value as a number, where it has one: the member's number; the
        /// hours from the reference time to where the forecast ends (an
        /// instant's lead, a statistic's end); for a level, GRIB2's first
        /// surface in the unit its label states (hectopascals on a pressure
        /// level), and GRIB1's level as eccodes' `level` reads it, a layer's
        /// first octet. `None` for a reference time, a forecast
        /// whose end is not a whole number of seconds from the reference time
        /// (a step in months), and a level with no value.
        pub number: Option<f64>,
        /// For a reference time, the time as RFC 3339, as
        /// [`crate::MessageInfo::reference_time`] gives it. `None` for the
        /// other kinds.
        pub time: Option<String>,
    }

    /// One message of a [`MessageGroup`], and where it sits.
    #[serde(rename_all = "camelCase")]
    #[cfg_attr(feature = "schema", schemars(rename_all = "camelCase"))]
    pub struct GroupCell {
        /// The message's index, which every message call takes.
        pub message: u32,
        /// Its position along each of the group's
        /// [`dimensions`](MessageGroup::dimensions), in their order, as an
        /// index into that dimension's values. Empty when the group has no
        /// dimension.
        pub at: Vec<u32>,
        /// When what the message describes is valid, as RFC 3339: the
        /// reference time plus the forecast value's `number` of hours, so the
        /// end of a statistic's period. `None` when that value has no number,
        /// or the reference time is not a date.
        pub valid_time: Option<String>,
    }
}

impl Session {
    /// The file's messages grouped into hypercubes (#2292): one
    /// [`MessageGroup`] per parameter and level type, with the levels,
    /// forecast steps, ensemble members and reference times it holds as its
    /// dimensions. See the module documentation for the rule.
    ///
    /// Every message is in exactly one group. The groups are in the order of
    /// their first message. Built from the codes the scan read; nothing is
    /// decoded.
    ///
    /// # Errors
    ///
    /// [`Error::WrongAddressing`] for a container of variables or of reports,
    /// which hold no messages to group.
    pub fn message_groups(&self) -> Result<Vec<MessageGroup>, Error> {
        match self.addressing() {
            Addressing::Variables => Err(wrong_addressing(
                Addressing::Variables,
                "message_groups",
                "variables",
            )),
            Addressing::Features => Err(wrong_addressing(
                Addressing::Features,
                "message_groups",
                "report_messages",
            )),
            Addressing::Messages => {
                #[cfg(any(feature = "grib1", feature = "grib2"))]
                return Ok(rule::groups(self));
                // A build with no GRIB reader opens no message container.
                #[cfg(not(any(feature = "grib1", feature = "grib2")))]
                Ok(Vec::new())
            }
        }
    }
}

#[cfg(any(feature = "grib1", feature = "grib2"))]
mod rule {
    use std::cmp::Ordering;

    use fieldglass_core::GridFingerprint;
    use fieldglass_core::cf::time::{Calendar, CfTime};

    use super::super::{LevelCodes, Reader, level_label_of};
    use super::{GroupCell, GroupDimension, GroupDimensionKind, GroupValue, HashMap, MessageGroup};
    use crate::api::MessageFingerprint;
    use crate::session::Session;
    use crate::session::lookup;

    /// Everything that keeps two messages apart. Two messages are in one
    /// group when their keys are equal.
    #[derive(Debug, Clone, PartialEq, Eq, Hash)]
    enum Key {
        #[cfg(feature = "grib1")]
        Grib1(Grib1Key),
        #[cfg(feature = "grib2")]
        Grib2(Grib2Key),
    }

    #[cfg(feature = "grib1")]
    #[derive(Debug, Clone, PartialEq, Eq, Hash)]
    struct Grib1Key {
        centre: u8,
        sub_centre: u8,
        process: u8,
        table_version: u8,
        parameter: u8,
        level_type: u8,
        time_unit: u8,
        time_range: u8,
        /// What of P1 and P2 the time-range indicator makes part of the
        /// product rather than its place on the forecast axis: P2 − P1 for a
        /// statistic over P1 to P2, P2 for any code but 0, 1 and 10.
        held: Option<i16>,
        number_included: u16,
        /// The PDS extension, its member's octets cleared.
        extension: Vec<u8>,
        grid: Grib1Grid,
    }

    /// A GRIB1 message's grid.
    #[cfg(feature = "grib1")]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    enum Grib1Grid {
        /// A GDS, as the ordinal of its first appearance in the file.
        Described(usize),
        /// No GDS: the predefined grid the PDS names.
        Predefined(u8),
    }

    #[cfg(feature = "grib2")]
    #[derive(Debug, Clone, PartialEq, Eq, Hash)]
    struct Grib2Key {
        centre: u16,
        sub_centre: u16,
        process_type: u8,
        process_id: u8,
        production_status: u8,
        data_type: u8,
        reference_significance: u8,
        discipline: u8,
        category: u8,
        number: u8,
        /// The local tables version, for a local category or number.
        local_tables: Option<u8>,
        product_template: u16,
        product_octets: Option<String>,
        surfaces: (u8, u8),
        ensemble_type: Option<u8>,
        derived_forecast: Option<u8>,
        time_unit: u8,
        statistics: Vec<StatisticCodes>,
        grid: GridFingerprint,
    }

    /// One statistical process as §4 writes it: the process, the unit and
    /// length of its range, and the type, unit and length of its increment.
    #[cfg(feature = "grib2")]
    type StatisticCodes = (u8, u8, u32, Option<u8>, Option<u8>, Option<u32>);

    /// Where a message sits in its group.
    #[derive(Debug, Clone, PartialEq, Eq, Hash)]
    struct Coords {
        member: Option<u8>,
        reference: String,
        /// The forecast's place on its axis, as written: GRIB2's forecast
        /// time, GRIB1's P1 (or P1 and P2 as one number for code 10).
        forecast: i64,
        level: Option<LevelId>,
    }

    /// A level as written, reduced so one value has one spelling.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    enum LevelId {
        #[cfg(feature = "grib1")]
        Grib1([u8; 2]),
        #[cfg(feature = "grib2")]
        Grib2(Option<(i64, i32)>, Option<(i64, i32)>),
    }

    /// One message, keyed, or why it has no key.
    struct Placed {
        key: Result<Key, &'static str>,
        coords: Coords,
    }

    /// A group as it fills.
    struct Building {
        key: Option<Key>,
        /// The messages and where each sits, in file order.
        members: Vec<(u32, Coords)>,
        taken: HashMap<Coords, u32>,
        not_grouped: Option<String>,
        /// Whether a pressure level, ordered from the highest pressure.
        pressure: bool,
        /// The statistic over a period that every message of the group is,
        /// worded, for a label whose forecast is a dimension.
        statistic: Option<String>,
        /// What else the label says: the ensemble type, a probability.
        qualifiers: Vec<String>,
        /// The grid, numbered from 0 in the order grids first appear in the
        /// file; `None` when it is not known.
        grid: Option<usize>,
    }

    /// A grid, for numbering the grids of a file.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    enum GridId {
        #[cfg(feature = "grib1")]
        Grib1(Grib1Grid),
        #[cfg(feature = "grib2")]
        Grib2(GridFingerprint),
    }

    pub(super) fn groups(session: &Session) -> Vec<MessageGroup> {
        let count = session.count();
        let mut building: Vec<Building> = Vec::new();
        let mut by_key: HashMap<Key, usize> = HashMap::new();
        #[cfg(feature = "grib1")]
        let mut grib1_grids: Vec<fieldglass_grib1::GridDescription> = Vec::new();
        let mut grids: HashMap<GridId, usize> = HashMap::new();
        for index in 0..count {
            let i = index as usize;
            let (placed, describe): (Placed, Describe) = match &session.reader {
                #[cfg(feature = "grib1")]
                Reader::Grib1(r) => grib1_placed(r, i, &mut grib1_grids),
                #[cfg(feature = "grib2")]
                Reader::Grib2(r) => grib2_placed(&r.messages()[i]),
                #[allow(unreachable_patterns)]
                _ => return Vec::new(),
            };
            let next = grids.len();
            let grid = describe.grid.map(|id| *grids.entry(id).or_insert(next));
            let alone = |reason: String, key: Option<Key>| Building {
                key,
                members: vec![(index, placed.coords.clone())],
                taken: HashMap::new(),
                not_grouped: Some(reason),
                pressure: describe.pressure,
                statistic: describe.statistic.clone(),
                qualifiers: describe.qualifiers.clone(),
                grid,
            };
            match placed.key {
                Err(why) => building.push(alone(format!("not grouped: {why}"), None)),
                Ok(key) => match by_key.get(&key) {
                    Some(&g) => match building[g].taken.get(&placed.coords) {
                        Some(&other) => building.push(alone(
                            format!(
                                "not grouped: message {other} has the same parameter, level, \
                                 forecast, member and reference time, and nothing this reads \
                                 tells the two apart"
                            ),
                            Some(key),
                        )),
                        None => {
                            let group = &mut building[g];
                            group.taken.insert(placed.coords.clone(), index);
                            group.members.push((index, placed.coords));
                        }
                    },
                    None => {
                        by_key.insert(key.clone(), building.len());
                        let mut taken = HashMap::new();
                        taken.insert(placed.coords.clone(), index);
                        building.push(Building {
                            key: Some(key),
                            members: vec![(index, placed.coords)],
                            taken,
                            not_grouped: None,
                            pressure: describe.pressure,
                            statistic: describe.statistic,
                            qualifiers: describe.qualifiers,
                            grid,
                        });
                    }
                },
            }
        }
        let mut infos = Infos {
            session,
            cache: HashMap::new(),
            clocks: HashMap::new(),
        };
        let grids: Vec<Option<usize>> = building.iter().map(|g| g.grid).collect();
        let mut groups: Vec<MessageGroup> = building
            .into_iter()
            .map(|group| finish(group, &mut infos))
            .collect();
        name_the_grids(&mut groups, &grids);
        // Two keys whose ids are the same 64 bits: the later group's id gains
        // its first message's index, so no two groups of a listing share one.
        let mut seen = std::collections::HashSet::new();
        for group in &mut groups {
            if !seen.insert(group.id.clone()) {
                let first = group.cells.iter().map(|c| c.message).min().unwrap_or(0);
                group.id = format!("{}-{first}", group.id);
                seen.insert(group.id.clone());
            }
        }
        groups
    }

    /// What a label says of a message beyond its parameter and level.
    #[derive(Default)]
    struct Describe {
        pressure: bool,
        statistic: Option<String>,
        qualifiers: Vec<String>,
        grid: Option<GridId>,
    }

    /// What a value's label is read from, of one message: what its
    /// [`MessageInfo`](crate::MessageInfo) would say, without the grid it
    /// would build.
    struct Described {
        fingerprint: MessageFingerprint,
        /// [`MessageInfo::forecast`](crate::MessageInfo::forecast).
        forecast: Option<String>,
        /// The seconds from the reference time to where it starts.
        lead: Option<i64>,
        /// [`MessageInfo::level`](crate::MessageInfo::level).
        level: Option<String>,
        /// [`MessageInfo::level_type`](crate::MessageInfo::level_type).
        level_type: Option<String>,
        /// The level's [`GroupValue::number`].
        level_number: Option<f64>,
    }

    /// [`Described`] messages, each read once, and the reference times
    /// valid times are counted from.
    struct Infos<'s> {
        session: &'s Session,
        cache: HashMap<u32, Described>,
        clocks: HashMap<String, Option<CfTime>>,
    }

    impl Infos<'_> {
        /// Hours since `reference`, an RFC 3339 time, on the proleptic
        /// Gregorian calendar GRIB counts in; `None` when it is not a date.
        fn clock(&mut self, reference: &str) -> Option<CfTime> {
            *self.clocks.entry(reference.to_string()).or_insert_with(|| {
                CfTime::parse(
                    &format!("hours since {reference}"),
                    Calendar::ProlepticGregorian,
                )
            })
        }

        fn of(&mut self, index: u32) -> &Described {
            let session = self.session;
            self.cache
                .entry(index)
                .or_insert_with(|| describe(session, index as usize))
        }
    }

    /// Message `index` [`Described`]. `index` is below the session's count.
    fn describe(session: &Session, index: usize) -> Described {
        match &session.reader {
            #[cfg(feature = "grib1")]
            Reader::Grib1(r) => {
                let pds = r.messages()[index].pds();
                Described {
                    fingerprint: super::super::grib1_fingerprint(r, index),
                    // As `MessageInfo::forecast` words it, with N (#1623).
                    forecast: Some(match r.number_included(index).ok() {
                        Some(n) => fieldglass_grib1::forecast_display_with_number_included(pds, n),
                        None => fieldglass_grib1::forecast_display(pds),
                    }),
                    lead: lookup::grib1_lead_seconds(r, index),
                    level: fieldglass_grib1::level_value_str(pds),
                    level_type: Some(fieldglass_grib1::level_type_str(pds)),
                    level_number: lookup::grib1_level(pds),
                }
            }
            #[cfg(feature = "grib2")]
            Reader::Grib2(r) => {
                let msg = &r.messages()[index];
                let common = msg.pds().common();
                // A pressure level's number is in hectopascals, as its label.
                let level_number = common.and_then(|c| {
                    let first = &c.first_surface;
                    if fieldglass_grib2::is_named_surface(first.surface_type) {
                        return None;
                    }
                    let shift = if first.surface_type == 100 { 2 } else { 0 };
                    decimal(first.scaled_value?, i32::from(first.scale_factor?) + shift)
                });
                Described {
                    fingerprint: super::super::grib2_fingerprint(msg),
                    forecast: fieldglass_grib2::product_forecast_display(msg.pds()),
                    lead: common.and_then(lookup::grib2_lead_seconds),
                    level: common.and_then(fieldglass_grib2::level_value_str),
                    level_type: common.map(fieldglass_grib2::level_type_str),
                    level_number,
                }
            }
            #[allow(unreachable_patterns)]
            _ => unreachable!("only a message stream is grouped"),
        }
    }

    /// The parameter's `(abbreviation, name, units)` of message `index`, as
    /// [`MessageInfo`](crate::MessageInfo) gives them.
    fn parameter_names(session: &Session, index: usize) -> super::super::ParameterNames {
        match &session.reader {
            #[cfg(feature = "grib1")]
            Reader::Grib1(r) => super::super::grib1_parameter(&r.messages()[index]),
            #[cfg(feature = "grib2")]
            Reader::Grib2(r) => super::super::grib2_parameter(&r.messages()[index]),
            #[allow(unreachable_patterns)]
            _ => unreachable!("only a message stream is grouped"),
        }
    }

    /// `value` times 10 to the `-scale`, correctly rounded: written as
    /// decimal text and read, so 9950 with scale 4 is the number `0.995`.
    #[cfg(feature = "grib2")]
    fn decimal(value: i64, scale: i32) -> Option<f64> {
        format!("{value}e{}", -scale).parse().ok()
    }

    /// One axis's values, each with the message its label is read from.
    struct Axis<T> {
        values: Vec<(T, u32)>,
        /// Where each value is in `values`, once they are in order.
        positions: HashMap<T, u32>,
    }

    impl<T: Eq + std::hash::Hash + Clone> Axis<T> {
        fn new() -> Self {
            Self {
                values: Vec::new(),
                positions: HashMap::new(),
            }
        }

        fn add(&mut self, value: &T, message: u32) {
            if !self.positions.contains_key(value) {
                self.positions.insert(value.clone(), 0);
                self.values.push((value.clone(), message));
            }
        }

        /// Puts the values in order, `before` saying which comes first.
        fn sort_by(&mut self, mut before: impl FnMut(&T, &T) -> Ordering) {
            self.values.sort_by(|(a, _), (b, _)| before(a, b));
            for (at, (value, _)) in self.values.iter().enumerate() {
                // A group holds fewer than 2^32 messages: indices are u32.
                self.positions
                    .insert(value.clone(), u32::try_from(at).unwrap_or(u32::MAX));
            }
        }

        /// Where `value` is, once sorted. Every value was added first.
        fn position(&self, value: &T) -> u32 {
            self.positions.get(value).copied().unwrap_or(0)
        }
    }

    fn finish(group: Building, infos: &mut Infos<'_>) -> MessageGroup {
        let mut members = Axis::new();
        let mut references = Axis::new();
        let mut forecasts = Axis::new();
        let mut levels = Axis::new();
        for (message, coords) in &group.members {
            if let Some(m) = coords.member {
                members.add(&m, *message);
            }
            references.add(&coords.reference, *message);
            forecasts.add(&coords.forecast, *message);
            if let Some(level) = coords.level {
                levels.add(&level, *message);
            }
        }
        members.sort_by(Ord::cmp);
        references.sort_by(Ord::cmp);
        forecasts.sort_by(Ord::cmp);
        let pressure = group.pressure;
        levels.sort_by(|a, b| level_order(*a, *b, pressure));

        let first = group.members[0].0;
        let (abbreviation, parameter, units) = parameter_names(infos.session, first as usize);
        let level_type = infos.of(first).level_type.clone();

        let member_values: Vec<GroupValue> = members
            .values
            .iter()
            .map(|(m, _)| GroupValue {
                label: format!("member {m}"),
                number: Some(f64::from(*m)),
                time: None,
            })
            .collect();
        let reference_values: Vec<GroupValue> = references
            .values
            .iter()
            .map(|(r, _)| GroupValue {
                label: reference_label(r),
                number: None,
                time: Some(r.clone()),
            })
            .collect();
        let forecast_values: Vec<GroupValue> = forecasts
            .values
            .iter()
            .map(|(f, message)| {
                let described = infos.of(*message);
                GroupValue {
                    label: described
                        .forecast
                        .clone()
                        .unwrap_or_else(|| format!("forecast time {f}")),
                    number: lookup::step_hours(&described.fingerprint, described.lead).0,
                    time: None,
                }
            })
            .collect();
        let level_values: Vec<GroupValue> = levels
            .values
            .iter()
            .map(|(_, message)| {
                let d = infos.of(*message);
                let label = LevelCodes::of_codes(&d.fingerprint, d.level.is_some()).map_or_else(
                    || d.level.clone().unwrap_or_default(),
                    |codes| level_label_of(&codes, d.level.as_deref(), d.level_type.as_deref()),
                );
                GroupValue {
                    label,
                    number: d.level_number,
                    time: None,
                }
            })
            .collect();

        let axes = [
            (GroupDimensionKind::Member, member_values),
            (GroupDimensionKind::ReferenceTime, reference_values),
            (GroupDimensionKind::Forecast, forecast_values),
            (GroupDimensionKind::Level, level_values),
        ];
        let varies: Vec<bool> = axes.iter().map(|(_, v)| v.len() > 1).collect();
        let level_fixed = axes[3]
            .1
            .first()
            .filter(|_| !varies[3])
            .map(|v| v.label.clone());
        let forecast_fixed = axes[2]
            .1
            .first()
            .filter(|_| !varies[2])
            .map(|v| v.label.clone());

        let mut label = vec![
            parameter
                .clone()
                .unwrap_or_else(|| "Unknown parameter".into()),
        ];
        if let Some(level) = level_fixed {
            label.push(level);
        } else if let Some(kind) = &level_type {
            label.push(kind.clone());
        }
        label.extend(group.qualifiers.iter().cloned());
        if !varies[0]
            && let Some(member) = axes[0].1.first()
        {
            label.push(member.label.clone());
        }
        if let Some(statistic) = &group.statistic {
            // A statistic says its period: the one forecast's words when it
            // is fixed, which name the period, and else what was done over
            // how long, which every value shares.
            match &forecast_fixed {
                Some(forecast) => label.push(forecast.clone()),
                None => label.push(statistic.clone()),
            }
        }

        // The valid time of each forecast value at each reference time.
        let hours: Vec<Option<f64>> = axes[2].1.iter().map(|v| v.number).collect();
        let starts: Vec<Option<CfTime>> = references
            .values
            .iter()
            .map(|(r, _)| infos.clock(r))
            .collect();

        let mut cells: Vec<GroupCell> = group
            .members
            .iter()
            .map(|(message, coords)| {
                let forecast = forecasts.position(&coords.forecast) as usize;
                let reference = references.position(&coords.reference) as usize;
                let mut at = Vec::new();
                if varies[0] {
                    at.push(coords.member.map_or(0, |m| members.position(&m)));
                }
                if varies[1] {
                    at.push(reference as u32);
                }
                if varies[2] {
                    at.push(forecast as u32);
                }
                if varies[3] {
                    at.push(coords.level.map_or(0, |l| levels.position(&l)));
                }
                let valid_time = match (&starts[reference], hours[forecast]) {
                    (Some(start), Some(h)) => start.date_time(h).map(|t| format!("{t}Z")),
                    _ => None,
                };
                GroupCell {
                    message: *message,
                    at,
                    valid_time,
                }
            })
            .collect();
        cells.sort_by(|a, b| a.at.cmp(&b.at));

        let mut dimensions = Vec::new();
        let mut fixed = Vec::new();
        for ((kind, values), varies) in axes.into_iter().zip(varies) {
            match values.len() {
                0 => {}
                _ if varies => dimensions.push(GroupDimension { kind, values }),
                _ => fixed.push(GroupDimension { kind, values }),
            }
        }

        let id = match (&group.key, &group.not_grouped) {
            (Some(key), None) => key_id(key),
            (Some(key), Some(_)) => format!("{}-{first}", key_id(key)),
            (None, _) => format!("{}-{first}", key_id_text("not grouped")),
        };
        MessageGroup {
            id,
            label: label.join(" · "),
            parameter,
            abbreviation,
            units,
            level_type,
            dimensions,
            fixed,
            cells,
            not_grouped: group.not_grouped,
        }
    }

    /// Where groups the rule formed share a label and are on different
    /// grids, each says which grid: `grid 2` for the second grid the file
    /// holds. Groups of one that were not grouped keep their labels.
    fn name_the_grids(groups: &mut [MessageGroup], grids: &[Option<usize>]) {
        let mut by_label: HashMap<String, Vec<usize>> = HashMap::new();
        for (at, group) in groups.iter().enumerate() {
            if group.not_grouped.is_none() {
                by_label.entry(group.label.clone()).or_default().push(at);
            }
        }
        for same in by_label.into_values() {
            let first = grids[same[0]];
            if same.iter().all(|&at| grids[at] == first) {
                continue;
            }
            for at in same {
                if let Some(grid) = grids[at] {
                    groups[at].label.push_str(&format!(" · grid {}", grid + 1));
                }
            }
        }
    }

    /// `2026-12-16 00:00 UTC` for `2026-12-16T00:00:00Z`, with the seconds
    /// where they are not 0; any other text as it is.
    fn reference_label(rfc3339: &str) -> String {
        match (
            rfc3339.get(..10),
            rfc3339.get(11..16),
            rfc3339.get(16..19),
            rfc3339.get(19..),
        ) {
            (Some(date), Some(clock), Some(seconds), Some("Z")) => {
                let seconds = if seconds == ":00" { "" } else { seconds };
                format!("{date} {clock}{seconds} UTC")
            }
            _ => rfc3339.to_string(),
        }
    }

    fn key_id(key: &Key) -> String {
        key_id_text(&format!("{key:?}"))
    }

    /// 16 hex digits of FNV-1a over `text`, the fold `core` fingerprints a
    /// grid with.
    fn key_id_text(text: &str) -> String {
        String::from(GridFingerprint::of(text.as_bytes()))
    }

    /// Levels in a slider's order: by value, the highest pressure first on a
    /// pressure level, the lowest value first on any other.
    fn level_order(a: LevelId, b: LevelId, pressure: bool) -> Ordering {
        let order = level_numbers(a)
            .partial_cmp(&level_numbers(b))
            .unwrap_or(Ordering::Equal);
        if pressure { order.reverse() } else { order }
    }

    /// A level's values as numbers, for ordering only.
    #[allow(clippy::cast_precision_loss)]
    fn level_numbers(level: LevelId) -> (f64, f64) {
        match level {
            #[cfg(feature = "grib1")]
            LevelId::Grib1(octets) => (f64::from(u16::from_be_bytes(octets)), 0.0),
            #[cfg(feature = "grib2")]
            LevelId::Grib2(first, second) => {
                let number = |s: Option<(i64, i32)>| {
                    s.map_or(f64::NEG_INFINITY, |(v, scale)| {
                        v as f64 * 10f64.powi(-scale)
                    })
                };
                (number(first), number(second))
            }
        }
    }

    // ---- GRIB2 ------------------------------------------------------------

    #[cfg(feature = "grib2")]
    fn grib2_placed(msg: &fieldglass_grib2::Grib2Message) -> (Placed, Describe) {
        use super::super::{grib2_fingerprint, surface_codes};
        use crate::api::MessageFingerprint;

        let fp = grib2_fingerprint(msg);
        let MessageFingerprint::Grib2 {
            product_octets,
            ensemble_type,
            ensemble_member,
            derived_forecast,
            local_centre,
            first_surface,
            second_surface,
            reference_time,
            statistics,
            ..
        } = fp
        else {
            unreachable!("a GRIB2 message has a GRIB2 fingerprint");
        };
        let mut describe = Describe::default();
        let common = msg.pds().common();
        let coords = |forecast: i64, level: Option<LevelId>| Coords {
            member: ensemble_member,
            reference: reference_time.clone(),
            forecast,
            level,
        };
        let Some(common) = common else {
            return (
                Placed {
                    key: Err("its product template is not one this build reads"),
                    coords: coords(0, None),
                },
                describe,
            );
        };
        let (Some(first), Some(second)) = (first_surface, second_surface) else {
            unreachable!("a template with a common part states both surfaces");
        };
        let level = match (surface_codes(&first), surface_codes(&second)) {
            (Some(a), Some(b)) => Ok((a.and_then(|s| s.1), b.and_then(|s| s.1))),
            _ => Err("its level is coded missing"),
        };
        let has_level = matches!(level, Ok((Some(_), _) | (_, Some(_))));
        let level_id = level
            .ok()
            .filter(|_| has_level)
            .map(|(a, b)| LevelId::Grib2(a, b));
        let placed_coords = coords(common.forecast_time, level_id);

        let unknown = if common.parameter_category == 255 || common.parameter_number == 255 {
            Some("its parameter is coded missing")
        } else if first.surface_type == 255 {
            Some("its level type is coded missing")
        } else if let Err(why) = level {
            Some(why)
        } else if common.forecast_time_unit == 255 {
            Some("its forecast time unit is coded missing")
        } else if statistics
            .iter()
            .any(|s| s.process == 255 || s.length_unit == 255)
        {
            Some("its statistical process is coded missing")
        } else if derived_forecast == Some(255) {
            Some("its derived forecast is coded missing")
        } else {
            None
        };

        describe.pressure = first.surface_type == 100;
        describe.grid = Some(GridId::Grib2(msg.gds().fingerprint));
        if let Some(kind) = ensemble_type {
            describe.qualifiers.push(
                fieldglass_grib2::lookup_ensemble_type(kind)
                    .map_or_else(|| format!("Ensemble type {kind}"), str::to_string),
            );
        }
        if let Some(code) = derived_forecast {
            describe
                .qualifiers
                .push(super::super::derived_forecast_wording(code));
        }
        if matches!(msg.pds().template_number, 5 | 9)
            && let Some(words) = probability_words(msg.pds().unread_octets())
        {
            describe.qualifiers.push(words);
        }
        if !statistics.is_empty() {
            describe.statistic = Some(
                statistics
                    .iter()
                    .map(|s| {
                        let process = fieldglass_grib2::lookup_statistical_process(s.process)
                            .map_or_else(
                                || format!("statistical process {}", s.process),
                                str::to_lowercase,
                            );
                        let length = fieldglass_grib2::time_range_unit_seconds(s.length_unit)
                            .and_then(|unit| i64::from(s.length).checked_mul(unit))
                            .map_or_else(
                                || format!("{} (time unit {})", s.length, s.length_unit),
                                duration_text,
                            );
                        format!("{process} over {length}")
                    })
                    .collect::<Vec<_>>()
                    .join(", "),
            );
        }

        let key = match unknown {
            Some(why) => Err(why),
            None => {
                let ids = msg.ids();
                Ok(Key::Grib2(Grib2Key {
                    centre: ids.centre,
                    sub_centre: ids.sub_centre,
                    process_type: common.generating_process_type,
                    process_id: common.forecast_process_id,
                    production_status: ids.production_status,
                    data_type: ids.data_type,
                    reference_significance: ids.reference_time_significance,
                    discipline: msg.is().discipline,
                    category: common.parameter_category,
                    number: common.parameter_number,
                    local_tables: local_centre.map(|_| ids.local_tables_version),
                    product_template: msg.pds().template_number,
                    product_octets,
                    surfaces: (first.surface_type, second.surface_type),
                    ensemble_type,
                    derived_forecast,
                    time_unit: common.forecast_time_unit,
                    statistics: statistics
                        .iter()
                        .map(|s| {
                            (
                                s.process,
                                s.length_unit,
                                s.length,
                                s.increment_type,
                                s.increment_unit,
                                s.increment,
                            )
                        })
                        .collect(),
                    grid: msg.gds().fingerprint,
                }))
            }
        };
        (
            Placed {
                key,
                coords: placed_coords,
            },
            describe,
        )
    }

    /// A probability's type and limits (templates 4.5 and 4.9, §4 octets 37
    /// to 47, Code Table 4.9) worded: `probability above 0.254`. `block` is
    /// the template's octets from 35. `None` when it is too short, or names a
    /// type the table does not define.
    #[cfg(feature = "grib2")]
    fn probability_words(block: &[u8]) -> Option<String> {
        use fieldglass_core::bits::sign_magnitude_to_i64;
        let limit = |at: usize| -> Option<String> {
            let scale = *block.get(at)?;
            let value = u32::from_be_bytes(block.get(at + 1..at + 5)?.try_into().ok()?);
            if scale == 0xFF || value == u32::MAX {
                return Some("missing".to_string());
            }
            let scale = i32::try_from(sign_magnitude_to_i64(u32::from(scale), 8)).ok()?;
            Some(fieldglass_grib2::scaled_value_text(
                sign_magnitude_to_i64(value, 32),
                scale,
            ))
        };
        let (lower, upper) = (limit(3)?, limit(8)?);
        Some(match block.get(2)? {
            0 => format!("probability below {lower}"),
            1 => format!("probability above {upper}"),
            2 => format!("probability between {lower} and {upper}"),
            3 => format!("probability above {lower}"),
            4 => format!("probability below {upper}"),
            _ => return None,
        })
    }

    /// A length of time as the message list words a lead: `6h`, `30min`,
    /// `90s`.
    fn duration_text(seconds: i64) -> String {
        if seconds % 3_600 == 0 {
            format!("{}h", seconds / 3_600)
        } else if seconds % 60 == 0 {
            format!("{}min", seconds / 60)
        } else {
            format!("{seconds}s")
        }
    }

    // ---- GRIB1 ------------------------------------------------------------

    #[cfg(feature = "grib1")]
    fn grib1_placed(
        reader: &fieldglass_grib1::Grib1Reader<super::super::Bytes>,
        index: usize,
        grids: &mut Vec<fieldglass_grib1::GridDescription>,
    ) -> (Placed, Describe) {
        let msg = &reader.messages()[index];
        let pds = msg.pds();
        let member = reader.ensemble_member(index).ok().flatten();
        let has_level = fieldglass_grib1::level_value_str(pds).is_some();
        let (forecast, held) = match pds.time_range {
            // P1 and P2 as one number.
            10 => (i64::from(u16::from_be_bytes([pds.p1, pds.p2])), None),
            // A forecast or an analysis at P1; P2 is not used.
            0 | 1 => (i64::from(pds.p1), None),
            // A statistic over P1 to P2: its length is the product.
            2..=5 => (
                i64::from(pds.p1),
                Some(i16::from(pds.p2) - i16::from(pds.p1)),
            ),
            // Any other code: P2 is held whole, whatever it means there.
            _ => (i64::from(pds.p1), Some(i16::from(pds.p2))),
        };
        let coords = Coords {
            member,
            reference: fieldglass_grib1::reference_time(pds),
            forecast,
            level: has_level.then_some(LevelId::Grib1([pds.level_value_1, pds.level_value_2])),
        };
        let mut describe = Describe {
            pressure: pds.level_type == 100,
            ..Describe::default()
        };
        if matches!(pds.time_range, 2..=5) {
            let name = match pds.time_range {
                2 => "range",
                3 => "average",
                4 => "accumulation",
                _ => "difference",
            };
            let length = i64::from(pds.p2) - i64::from(pds.p1);
            let length = fieldglass_grib1::time_range_unit_seconds(pds.time_unit)
                .and_then(|unit| length.checked_mul(unit))
                .map_or_else(
                    || format!("{length} (time unit {})", pds.time_unit),
                    duration_text,
                );
            describe.statistic = Some(format!("{name} over {length}"));
        } else if !matches!(pds.time_range, 0 | 1 | 10) {
            describe.statistic = Some(format!("time range {}", pds.time_range));
        }

        let grid = match msg.gds() {
            Some(fieldglass_grib1::GridDescription::Unsupported { .. }) => {
                Err("its grid is of a type this build does not read")
            }
            Some(gds) => Ok(Grib1Grid::Described(
                match grids.iter().position(|g| g == gds) {
                    Some(at) => at,
                    None => {
                        grids.push(gds.clone());
                        grids.len() - 1
                    }
                },
            )),
            None if pds.grid_number == 255 => Err("it names no grid"),
            // A predefined grid this build has no catalog entry for: its
            // number is the grid.
            None => Ok(Grib1Grid::Predefined(pds.grid_number)),
        };
        let extension = reader
            .pds_extension(index)
            .ok()
            .zip(reader.ensemble_member_octets(index).ok())
            .map(|(octets, member_octets)| {
                let mut octets = octets.into_owned();
                if let Some(range) = member_octets {
                    octets[range].fill(0);
                }
                octets
            });

        describe.grid = grid.ok().map(GridId::Grib1);
        let key = if pds.parameter_id == 255 {
            Err("its parameter is coded missing")
        } else if pds.level_type == 255 {
            Err("its level type is coded missing")
        } else if has_level && lookup::grib1_level(pds).is_none() {
            Err("its level is coded missing")
        } else if pds.time_unit == 255 {
            Err("its time unit is coded missing")
        } else {
            match (grid, extension) {
                (Err(why), _) => Err(why),
                (_, None) => Err("its PDS extension could not be read"),
                (Ok(grid), Some(extension)) => Ok(Key::Grib1(Grib1Key {
                    centre: pds.originating_centre,
                    sub_centre: pds.sub_centre,
                    process: pds.generating_process,
                    table_version: pds.table_version,
                    parameter: pds.parameter_id,
                    level_type: pds.level_type,
                    time_unit: pds.time_unit,
                    time_range: pds.time_range,
                    held,
                    number_included: reader.number_included(index).unwrap_or(0),
                    extension,
                    grid,
                })),
            }
        };
        (Placed { key, coords }, describe)
    }
}
