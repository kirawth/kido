use kido_core::Error;
use kido_core::switches::{Place, SwitchStore};
use redis::cmd;

use crate::Redis;
use crate::hub::script;

/// Each place is a set with the names of the commands that are off there.
const ANY_OFF: &str = "
for _, key in ipairs(KEYS) do
    for _, command in ipairs(ARGV) do
        if redis.call('SISMEMBER', key, command) == 1 then return 1 end
    end
end
return 0";

impl Redis {
    fn switches_key(&self, place: Place) -> String {
        let place = match place {
            Place::Guild(guild) => format!("guild:{guild}"),
            Place::Channel(channel) => format!("channel:{channel}"),
            _ => "everywhere".to_owned(),
        };
        format!("{}:switches:{place}", self.prefix)
    }
}

/// Remembers in Redis which commands are off, for all processes and also after a restart. Pass it to
/// [`Switches::new`](kido_core::switches::Switches::new).
impl SwitchStore for Redis {
    async fn any_off(&self, places: &[Place], commands: &[&str]) -> Result<bool, Error> {
        let keys: Vec<_> = places.iter().map(|&place| self.switches_key(place)).collect();
        let mut command = script(ANY_OFF, &keys);
        command.arg(commands);
        Ok(self.run(command).await?)
    }

    async fn set(&self, place: Place, command: &str, off: bool) -> Result<(), Error> {
        let mut change = cmd(if off { "SADD" } else { "SREM" });
        change.arg(self.switches_key(place)).arg(command);
        self.run::<u32>(change).await?;
        Ok(())
    }

    async fn off_in(&self, place: Place) -> Result<Vec<String>, Error> {
        let mut command = cmd("SMEMBERS");
        command.arg(self.switches_key(place));
        Ok(self.run(command).await?)
    }
}
