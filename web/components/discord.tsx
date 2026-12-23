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
