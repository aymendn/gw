/** gw's mark: a blue tile with a terminal cursor in it. */
export function Logo({ size = 20, className }: { size?: number; className?: string }) {
  return (
    <svg width={size} height={size} viewBox="0 0 32 32" className={className} aria-hidden>
      <rect width="32" height="32" rx="9" fill="#006FEE" />
      <rect x="9" y="9" width="6" height="14" rx="1.5" fill="white" />
    </svg>
  );
}
