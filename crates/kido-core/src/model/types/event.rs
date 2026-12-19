// Written by spec/generate.py. Edit spec/config.py instead of this file.

use super::*;

int_enum! {
/// Discord scheduled event kind.
pub enum ScheduledEventKind {
    None = 0,
    StageInstance = 1,
    Voice = 2,
    External = 3,
}
}

int_enum! {
/// Discord scheduled event status.
pub enum ScheduledEventStatus {
    Scheduled = 1,
    Active = 2,
    Completed = 3,
    Canceled = 4,
}
}

int_enum! {
/// Discord scheduled event privacy.
pub enum ScheduledEventPrivacy {
    GuildOnly = 2,
}
}

int_enum! {
/// Discord frequency.
pub enum Frequency {
    Yearly = 0,
    Monthly = 1,
    Weekly = 2,
    Daily = 3,
}
}

int_enum! {
/// Discord weekday.
pub enum Weekday {
    Monday = 0,
    Tuesday = 1,
    Wednesday = 2,
    Thursday = 3,
    Friday = 4,
    Saturday = 5,
    Sunday = 6,
}
}

int_enum! {
/// Discord month.
pub enum Month {
    January = 1,
    February = 2,
    March = 3,
    April = 4,
    May = 5,
    June = 6,
    July = 7,
    August = 8,
    September = 9,
    October = 10,
    November = 11,
    December = 12,
}
}

object! {
/// Discord scheduled event object.
pub struct ScheduledEvent {
    pub id: ScheduledEventId,
    pub guild_id: GuildId,
    pub name: String,
    pub description: Option<String>,
    pub channel_id: Option<ChannelId>,
    pub creator_id: Option<UserId>,
    pub creator: Option<User>,
    pub image: Option<ImageHash>,
    pub scheduled_start_time: Timestamp,
    pub scheduled_end_time: Option<Timestamp>,
    pub status: ScheduledEventStatus,
    pub entity_type: ScheduledEventKind,
    pub entity_id: Option<AnyId>,
    pub recurrence_rule: Option<RecurrenceRule>,
    pub user_count: Option<u32>,
    pub privacy_level: ScheduledEventPrivacy,
    pub user_rsvp: Option<ScheduledEventUser>,
    pub guild_scheduled_event_exceptions: Vec<ScheduledEventException>,
    pub entity_metadata: Option<ScheduledEventMetadata>,
}
}

object! {
/// Discord scheduled event exception object.
pub struct ScheduledEventException {
    pub event_id: ScheduledEventId,
    pub event_exception_id: AnyId,
    pub scheduled_start_time: Option<Timestamp>,
    pub scheduled_end_time: Option<Timestamp>,
    pub is_canceled: bool,
}
}

object! {
/// Discord scheduled event metadata object.
pub struct ScheduledEventMetadata {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub location: Option<String>,
}
}

object! {
/// Discord recurrence rule object.
pub struct RecurrenceRule {
    pub start: Timestamp,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end: Option<Timestamp>,
    pub frequency: Frequency,
    pub interval: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by_weekday: Option<Vec<Weekday>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by_n_weekday: Option<Vec<NthWeekday>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by_month: Option<Vec<Month>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by_month_day: Option<Vec<i32>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by_year_day: Option<Vec<i32>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub count: Option<u32>,
}
}

object! {
/// Discord nth weekday object.
pub struct NthWeekday {
    pub n: u32,
    pub day: Weekday,
}
}

object! {
/// Discord scheduled event user object.
pub struct ScheduledEventUser {
    pub guild_scheduled_event_id: ScheduledEventId,
    pub guild_scheduled_event_exception_id: Option<AnyId>,
    pub user_id: UserId,
    pub user: Option<User>,
    pub member: Option<Member>,
    pub response: u8,
}
}

object! {
/// Discord scheduled event user count object.
pub struct ScheduledEventUserCount {
    pub guild_scheduled_event_count: u32,
    pub guild_scheduled_event_exception_counts: HashMap<AnyId, u32>,
}
}
