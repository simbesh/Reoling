//! Live alarm state (Baichuan command 33), independent of recorded events.
use serde::Deserialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Detection {
    Motion,
    Person,
    Vehicle,
    Animal,
    Crying,
}

impl Detection {
    pub const ALL: [Self; 5] = [
        Self::Motion,
        Self::Person,
        Self::Vehicle,
        Self::Animal,
        Self::Crying,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Motion => "Motion",
            Self::Person => "Person",
            Self::Vehicle => "Vehicle",
            Self::Animal => "Pet / animal",
            Self::Crying => "Crying",
        }
    }
}

/// A push can omit status or AItype. Missing fields leave that part of
/// the previous state alone; an explicit `none` clears it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlarmUpdate {
    pub channel_id: u8,
    /// In `Detection::ALL` order. `None` leaves that detection unchanged.
    pub states: [Option<bool>; 5],
}

#[derive(Default, Deserialize)]
struct Body {
    #[serde(rename = "AlarmEventList", default)]
    alarms: List,
}

#[derive(Default, Deserialize)]
struct List {
    #[serde(rename = "AlarmEvent", default)]
    events: Vec<Event>,
}

#[derive(Deserialize)]
struct Event {
    #[serde(rename = "channelId")]
    channel: Option<u8>,
    status: Option<String>,
    #[serde(rename = "AItype")]
    ai: Option<String>,
}

pub fn parse(payload: &[u8]) -> Result<Vec<AlarmUpdate>, quick_xml::DeError> {
    let body: Body = quick_xml::de::from_reader(payload)?;
    Ok(body
        .alarms
        .events
        .into_iter()
        .filter_map(|event| {
            let channel_id = event.channel?;
            if event.status.is_none() && event.ai.is_none() {
                return None;
            }
            let tokens = |s: &str| {
                s.split(|c: char| c == ',' || c.is_ascii_whitespace())
                    .filter(|s| !s.is_empty())
                    .map(str::to_ascii_lowercase)
                    .collect::<Vec<_>>()
            };
            let status = event.status.as_deref().map(tokens);
            let ai = event.ai.as_deref().map(tokens);
            let contains = |v: &Vec<String>, token| v.iter().any(|s| s == token);
            let mut states = [None; 5];
            states[0] = status
                .as_ref()
                .map(|s| contains(s, "md") || contains(s, "pir"));
            if let Some(ai) = &ai {
                // Some cameras report unclassified motion as AItype=other.
                if contains(ai, "other") {
                    states[0] = Some(true);
                } else if status.is_none() {
                    states[0] = Some(false);
                }
                for (index, token) in [(1, "people"), (2, "vehicle"), (3, "dog_cat"), (4, "cry")] {
                    states[index] = Some(contains(ai, token));
                }
            }
            Some(AlarmUpdate { channel_id, states })
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_simultaneous_detections_and_channel_specific_clears() {
        let updates = parse(br#"<body><AlarmEventList version="1.1">
            <AlarmEvent><channelId>2</channelId><status>MD</status><AItype>people, vehicle,dog_cat,cry</AItype></AlarmEvent>
            <AlarmEvent><channelId>7</channelId><status>none</status><AItype>none</AItype></AlarmEvent>
            </AlarmEventList></body>"#).unwrap();
        assert_eq!(
            updates,
            vec![
                AlarmUpdate {
                    channel_id: 2,
                    states: [Some(true); 5]
                },
                AlarmUpdate {
                    channel_id: 7,
                    states: [Some(false); 5]
                },
            ]
        );
    }

    #[test]
    fn preserves_absent_fields_and_ignores_unrelated_pushes() {
        let updates = parse(br#"<body><AlarmEventList>
            <AlarmEvent><channelId>0</channelId><status>MD,visitor</status></AlarmEvent>
            <AlarmEvent><channelId>1</channelId><AItype>other</AItype></AlarmEvent>
            <AlarmEvent><channelId>2</channelId><status>none</status><AItype>people_extra,unknown</AItype></AlarmEvent>
            <AlarmEvent><status>MD</status></AlarmEvent>
            <DayNightEvent><channelId>3</channelId></DayNightEvent>
            </AlarmEventList></body>"#).unwrap();
        assert_eq!(updates.len(), 3);
        assert_eq!(updates[0].states, [Some(true), None, None, None, None]);
        assert_eq!(
            updates[1].states,
            [
                Some(true),
                Some(false),
                Some(false),
                Some(false),
                Some(false)
            ]
        );
        assert_eq!(updates[2].states, [Some(false); 5]);
        assert!(parse(b"<body><DayNightEventList/></body>")
            .unwrap()
            .is_empty());
        assert!(parse(b"<body><AlarmEventList>").is_err());
    }
}
