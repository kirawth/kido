'use client';

import { Check, Copy } from 'lucide-react';
import { useState } from 'react';

const COMMAND = 'cargo add kido';

/** The install command. Clicking it copies it. */
export function Install() {
  const [copied, setCopied] = useState(false);

  async function copy() {
    await navigator.clipboard.writeText(COMMAND);
    setCopied(true);
    setTimeout(() => setCopied(false), 2000);
  }

  return (
    <button
      type="button"
      onClick={copy}
      aria-label={`Copy ${COMMAND}`}
      className="flex h-13 cursor-pointer items-center gap-4 border-2 border-current px-5 font-mono"
    >
      {COMMAND}
      {copied ? <Check className="size-4" aria-hidden /> : <Copy className="size-4" aria-hidden />}
      <span role="status" className="sr-only">
        {copied ? 'Copied' : ''}
      </span>
    </button>
  );
}
