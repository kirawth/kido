# Security

Please report problems [in private](https://github.com/kirawth/kido/security/advisories/new), not in an issue. Say what an attacker can do and how, and which version you use. You will get an answer within a week.

Fixes are released for the newest major version.

Of special interest are:

- Tokens or message content that reach the log, an error or Discord
- Input from users that changes which REST route is called
- A request over HTTP that an endpoint takes although Discord did not sign it
- Access to Redis that is enough to give a bot orders
- Anything that lets someone who is not an owner use `gyo`, or that shows a secret which it should hide

An owner who gets around `gyo`'s redaction on purpose is not a problem, because it only prevents accidents. Neither is what an owner can do with the feature `shell`.
