'use client';

import { useCallback, useEffect, useRef, useState } from 'react';
import { BotAvatar, Card, Message, Window } from './discord';

const NAME = '/whois';
const OPTION = 'user';
const VALUE = 'rin';
const LETTERS = NAME.length + VALUE.length;

/** Types a command into Discord and shows the answer. Without scripts or motion, the answer is there at once. */
export function SpokenCommand() {
  const [letters, setLetters] = useState(0);
  const [answered, setAnswered] = useState(true);
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);

  const play = useCallback(() => {
    clearTimeout(timer.current);
    setAnswered(false);
    let typed = 0;
    const type = () => {
      setLetters(typed);
      if (typed < LETTERS) {
        typed += 1;
        timer.current = setTimeout(type, typed === NAME.length + 1 ? 420 : 95);
      } else {
        timer.current = setTimeout(() => {
          setAnswered(true);
          setLetters(0);
        }, 650);
      }
    };
    type();
  }, []);

  useEffect(() => {
    if (matchMedia('(prefers-reduced-motion: reduce)').matches) return;
    timer.current = setTimeout(play, 900);
    return () => clearTimeout(timer.current);
  }, [play]);

  const picking = letters >= NAME.length;
  return (
    <Window
      channel="general"
      input={
        letters === 0 ? (
          <button type="button" onClick={play} className="w-full cursor-pointer text-left text-[#b5bac1] hover:text-white">
            Say <span className="font-mono">/whois</span> again
          </button>
        ) : (
          <p aria-hidden className="flex items-center gap-2">
            <span className="text-white">{NAME.slice(0, letters)}</span>
            {picking && (
              <span className="flex overflow-hidden rounded bg-[#1e1f22] text-sm">
                <span className="px-1.5 py-0.5 text-[#b5bac1]">{OPTION}</span>
                <span className="min-w-8 bg-[#2b2d31] px-1.5 py-0.5 text-white">
                  {VALUE.slice(0, letters - NAME.length)}
                </span>
              </span>
            )}
            <span className="caret h-5 w-0.5 bg-white" />
          </p>
        )
      }
    >
      {answered ? (
        <div className="arrive">
          <Message user="Whoami" avatar={<BotAvatar />} bot above={<>mika used <b>/whois</b></>}>
            <Card>
              <p className="font-semibold text-white">rin</p>
              <dl className="mt-2 flex flex-wrap gap-x-6 gap-y-2 text-sm">
                <div>
                  <dt className="font-semibold text-white">ID</dt>
                  <dd>700000000000000000</dd>
                </div>
                <div>
                  <dt className="font-semibold text-white">Joined Discord</dt>
                  <dd>
                    <span className="rounded-sm bg-[#3f4147] px-0.5">6 years ago</span>
                  </dd>
                </div>
              </dl>
            </Card>
          </Message>
        </div>
      ) : (
        <div aria-hidden className="mx-4 mb-2 rounded-md bg-[#2b2d31] p-3 text-sm">
          <p className="font-semibold text-white">
            {NAME} <span className="ml-1 rounded bg-[#1e1f22] px-1.5 py-0.5 font-normal text-[#dbdee1]">{OPTION}</span>
          </p>
          <p className="mt-1.5 text-[#b5bac1]">{picking ? 'Who to look up' : 'Look somebody up'}</p>
        </div>
      )}
    </Window>
  );
}
