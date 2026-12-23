/** The wide logo, in the version for the current theme. */
export function Logo() {
  return (
    <>
      <img src="/brand/kido-logo-light.svg" alt="Kido" width={86} height={32} className="dark:hidden" />
      <img src="/brand/kido-logo-dark.svg" alt="Kido" width={86} height={32} className="hidden dark:block" />
    </>
  );
}
