//! Options that are more than what Discord offers.

mod text_option {
    use kido::prelude::*;

    // #region text-option
    use std::str::FromStr;

    /// Typed as `T-15`.
    #[derive(TextOption)]
    struct Ticket(u32);

    impl FromStr for Ticket {
        type Err = &'static str;

        fn from_str(text: &str) -> Result<Self, Self::Err> {
            text.strip_prefix("T-")
                .and_then(|number| number.parse().ok())
                .map(Self)
                .ok_or("has to be a ticket such as `T-15`")
        }
    }

    /// Show a ticket
    #[derive(Command)]
    struct ShowTicket {
        /// Which one
        ticket: Ticket,
    }
    // #endregion
}

mod list {
    use kido::prelude::*;

    // #region list
    /// Give a role to some people
    #[derive(Command)]
    #[command(prefix)]
    struct Give {
        /// Who
        users: Vec<Member>,
        /// Which role
        role: Role,
    }
    // #endregion
}
