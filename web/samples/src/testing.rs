//! How bots can be tested.

// #region unit
use kido::prelude::*;

#[derive(Component)]
#[component("vote:{poll}:{option}")]
struct Vote {
    poll: u64,
    option: u8,
}

#[test]
fn a_vote_fits_into_a_custom_id() {
    let vote = Vote { poll: u64::MAX, option: u8::MAX };
    assert!(vote.custom_id().len() <= 100);
}

/// Look at a poll
#[derive(Command)]
#[command(contexts(Guild))]
struct Poll {
    /// Its number
    #[option(min = 1)]
    id: u64,
}

#[test]
fn the_command_looks_right_to_users() {
    let command = Poll::definition();
    assert_eq!(command.name, "poll");
    assert!(command.options[0].required);
}
// #endregion
