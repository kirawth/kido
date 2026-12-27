import type { ReactNode } from 'react';

type Props = { user: string; avatar: ReactNode; bot?: boolean; above?: ReactNode; children: ReactNode };

/** A message as Discord shows it. */
export function Message({ user, avatar, bot, above, children }: Props) {
  return (
    <div className="px-4 py-3 text-[0.95rem] leading-snug text-[#dbdee1]">
      {above && <p className="mb-1 truncate pl-13 text-sm text-[#b5bac1]">{above}</p>}
      <div className="flex gap-3">
        <div className="size-10 shrink-0 overflow-hidden rounded-full">{avatar}</div>
        <div className="min-w-0 flex-1">
          <p className="font-medium text-white">
            {user}
            {bot && <span className="ml-1.5 rounded-sm bg-[#5865f2] px-1 py-px text-[0.65rem] font-semibold">APP</span>}
          </p>
          {children}
        </div>
      </div>
    </div>
  );
}

/** The background that messages are on. */
export function Channel({ label, children }: { label: string; children: ReactNode }) {
  return (
    <figure aria-label={label} className="flex flex-col justify-center bg-[#313338] py-3">
      {children}
    </figure>
  );
}

/** A Discord window that is open on one channel. */
export function Window({ channel, children, input }: { channel: string; children: ReactNode; input: ReactNode }) {
  return (
    <div className="flex h-full flex-col overflow-hidden rounded-lg border border-[#1e1f22] bg-[#313338] text-[#dbdee1]">
      <p className="border-b border-[#1e1f22] px-4 py-3 text-sm font-semibold text-white">
        <span aria-hidden className="mr-2 text-[#949ba4]">#</span>
        {channel}
      </p>
      <div className="relative flex flex-1 flex-col justify-end overflow-hidden">{children}</div>
      <div className="mx-4 mb-4 min-h-11 rounded-md bg-[#383a40] px-4 py-2.5 text-[0.95rem]">{input}</div>
    </div>
  );
}

/** Content with a coloured edge: an embed, or a container. */
export function Card({ accent = '#ffd23f', children }: { accent?: string; children: ReactNode }) {
  return (
    <div className="mt-1.5 max-w-88 rounded border-l-4 bg-[#2b2d31] p-3" style={{ borderColor: accent }}>
      {children}
    </div>
  );
}

export function BotAvatar() {
  return <img src="/brand/kido-icon.svg" alt="" width={40} height={40} />;
}

export function UserAvatar({ name }: { name: string }) {
  return (
    <span aria-hidden className="flex size-full items-center justify-center bg-[#6c5fc0] font-semibold text-white">
      {name.slice(0, 1).toUpperCase()}
    </span>
  );
}
