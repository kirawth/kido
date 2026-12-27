'use client';

import { type FormEvent, type ReactNode, useState } from 'react';
import { BotAvatar, Card, Message, Window } from './discord';

export type Step = { name: string; text: string; code: ReactNode };

const BUTTON = 'mt-3 cursor-pointer rounded px-4 py-2 text-sm font-medium text-white';

/** A ticket bot to click through, beside the code that runs at each step: panel, form, thread, close. */
export function TicketTour({ steps }: { steps: Step[] }) {
  const [step, setStep] = useState(0);
  const [subject, setSubject] = useState('My badge is missing');
  const opened = step > 1;

  function send(event: FormEvent) {
    event.preventDefault();
    setStep(2);
  }

  return (
    <div className="grid grid-cols-1 gap-6 lg:grid-cols-[minmax(0,5fr)_minmax(0,7fr)] lg:gap-10">
      <div className="h-120 lg:sticky lg:top-24">
        <Window
          channel={opened ? subject : 'support'}
          input={
            step === 3 ? (
              <button type="button" onClick={() => setStep(0)} className="w-full cursor-pointer text-left text-white">
                Start again
              </button>
            ) : (
              <span className="text-[#b5bac1]">{step === 1 ? 'Fill in the form' : 'Press the button above'}</span>
            )
          }
        >
          {!opened && (
            <Message user="Helpdesk" avatar={<BotAvatar />} bot above={<>mika used <b>/panel</b></>}>
              <Card>
                <p className="text-lg font-bold text-white">Need help?</p>
                <p>We will talk in private.</p>
                <button type="button" onClick={() => setStep(1)} className={`${BUTTON} bg-[#4752c4] hover:bg-[#3c45a5]`}>
                  Open a ticket
                </button>
              </Card>
            </Message>
          )}
          {opened && (
            <div className="arrive">
              <Message user="Helpdesk" avatar={<BotAvatar />} bot>
                <Card accent="#4e5058">
                  <p className="text-lg font-bold break-words text-white">{subject}</p>
                  <p>
                    <span className="rounded-sm bg-[#3c4270] px-0.5 text-[#c9cdfb]">@you</span>
                  </p>
                  <button type="button" onClick={() => setStep(3)} className={`${BUTTON} bg-[#c02c31] hover:bg-[#a12529]`}>
                    Close
                  </button>
                </Card>
              </Message>
            </div>
          )}
          {step === 3 && (
            <div role="status" className="arrive">
              <Message user="Helpdesk" avatar={<BotAvatar />} bot above={<>you pressed <b>Close</b></>}>
                <p>Ticket closed.</p>
              </Message>
            </div>
          )}
          {step === 1 && (
            <div className="absolute inset-0 flex items-center justify-center bg-black/60 p-4">
              <form onSubmit={send} className="arrive w-full max-w-88 rounded-lg bg-[#313338] p-4">
                <p className="text-lg font-bold text-white">Open a ticket</p>
                <label className="mt-4 block text-sm font-semibold text-white">
                  What is it about?
                  <input
                    autoFocus
                    required
                    maxLength={80}
                    value={subject}
                    onChange={(event) => setSubject(event.target.value)}
                    className="mt-2 block h-11 w-full rounded bg-[#1e1f22] px-3 text-base font-normal text-white"
                  />
                </label>
                <div className="mt-4 flex justify-end gap-4 text-sm font-medium text-white">
                  <button type="button" onClick={() => setStep(0)} className="cursor-pointer px-2 hover:underline">
                    Cancel
                  </button>
                  <button type="submit" className="cursor-pointer rounded bg-[#4752c4] px-5 py-2.5 hover:bg-[#3c45a5]">
                    Submit
                  </button>
                </div>
              </form>
            </div>
          )}
        </Window>
      </div>
      <div className="min-w-0">
        <ol className="flex flex-wrap gap-y-2 text-sm font-semibold">
          {steps.map(({ name }, index) => (
            <li key={name}>
              <button
                type="button"
                aria-current={index === step ? 'step' : undefined}
                onClick={() => setStep(index)}
                className="stroke -mr-2 h-11 cursor-pointer bg-fd-secondary pr-7 pl-3 sm:pr-9 sm:pl-5 aria-[current]:bg-yellow aria-[current]:text-ink"
              >
                {name}
              </button>
            </li>
          ))}
        </ol>
        {steps.map(({ name, text, code }, index) => (
          <div key={name} hidden={index !== step}>
            <p className="my-5 max-w-2xl leading-relaxed text-fd-muted-foreground">{text}</p>
            {code}
          </div>
        ))}
      </div>
    </div>
  );
}
