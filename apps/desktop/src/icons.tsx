/** Встроенные SVG-иконки (без внешних шрифтов и CDN — CSP разрешает только 'self'). */

import type { Platform } from '@ecosystem/protocol';

type IconProps = { size?: number | undefined; className?: string | undefined };

const svg = (size: number, className: string | undefined, children: React.ReactNode) => (
  <svg
    width={size}
    height={size}
    viewBox="0 0 24 24"
    fill="none"
    stroke="currentColor"
    strokeWidth={1.8}
    strokeLinecap="round"
    strokeLinejoin="round"
    className={className}
    aria-hidden="true"
  >
    {children}
  </svg>
);

export const LaptopIcon = ({ size = 24, className }: IconProps) =>
  svg(size, className, <>
    <rect x="4" y="5" width="16" height="11" rx="1.5" />
    <path d="M2 19h20" />
  </>);

export const DesktopIcon = ({ size = 24, className }: IconProps) =>
  svg(size, className, <>
    <rect x="3" y="4" width="18" height="12" rx="1.5" />
    <path d="M9 20h6M12 16v4" />
  </>);

export const PhoneIcon = ({ size = 24, className }: IconProps) =>
  svg(size, className, <>
    <rect x="7" y="2.5" width="10" height="19" rx="2.2" />
    <path d="M11 18.5h2" />
  </>);

export function PlatformIcon({ platform, size = 24, className }: IconProps & { platform: Platform | null }) {
  switch (platform) {
    case 'android':
    case 'ios':
      return <PhoneIcon size={size} className={className} />;
    case 'macos':
      return <LaptopIcon size={size} className={className} />;
    default:
      return <DesktopIcon size={size} className={className} />;
  }
}

export const ArrowUpIcon = ({ size = 16, className }: IconProps) =>
  svg(size, className, <path d="M12 19V5M6 11l6-6 6 6" />);

export const ArrowDownIcon = ({ size = 16, className }: IconProps) =>
  svg(size, className, <path d="M12 5v14M6 13l6 6 6-6" />);

export const WarnIcon = ({ size = 16, className }: IconProps) =>
  svg(size, className, <>
    <path d="M12 3 2 20h20L12 3Z" />
    <path d="M12 10v4M12 17h.01" />
  </>);

export const GearIcon = ({ size = 18, className }: IconProps) =>
  svg(size, className, <>
    <circle cx="12" cy="12" r="3" />
    <path d="M19.4 15a1.7 1.7 0 0 0 .3 1.8l.1.1a2 2 0 1 1-2.8 2.8l-.1-.1a1.7 1.7 0 0 0-1.8-.3 1.7 1.7 0 0 0-1 1.5V21a2 2 0 1 1-4 0v-.1a1.7 1.7 0 0 0-1.1-1.5 1.7 1.7 0 0 0-1.8.3l-.1.1a2 2 0 1 1-2.8-2.8l.1-.1a1.7 1.7 0 0 0 .3-1.8 1.7 1.7 0 0 0-1.5-1H3a2 2 0 1 1 0-4h.1a1.7 1.7 0 0 0 1.5-1.1 1.7 1.7 0 0 0-.3-1.8l-.1-.1a2 2 0 1 1 2.8-2.8l.1.1a1.7 1.7 0 0 0 1.8.3H9a1.7 1.7 0 0 0 1-1.5V3a2 2 0 1 1 4 0v.1a1.7 1.7 0 0 0 1 1.5 1.7 1.7 0 0 0 1.8-.3l.1-.1a2 2 0 1 1 2.8 2.8l-.1.1a1.7 1.7 0 0 0-.3 1.8V9a1.7 1.7 0 0 0 1.5 1H21a2 2 0 1 1 0 4h-.1a1.7 1.7 0 0 0-1.5 1Z" />
  </>);

export const CloseIcon = ({ size = 16, className }: IconProps) => svg(size, className, <path d="M6 6l12 12M18 6 6 18" />);

export const FolderIcon = ({ size = 16, className }: IconProps) =>
  svg(size, className, <path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V7Z" />);

export const ClipboardIcon = ({ size = 16, className }: IconProps) =>
  svg(size, className, <>
    <rect x="6" y="4" width="12" height="17" rx="2" />
    <path d="M9 4.5V3h6v1.5" />
  </>);

export const LockIcon = ({ size = 16, className }: IconProps) =>
  svg(size, className, <>
    <rect x="5" y="11" width="14" height="10" rx="2" />
    <path d="M8 11V8a4 4 0 0 1 8 0v3" />
  </>);

export const AppLogo = ({ size = 28 }: { size?: number }) => (
  <svg width={size} height={size} viewBox="0 0 32 32" aria-hidden="true">
    <defs>
      <linearGradient id="eco-logo" x1="0" y1="0" x2="0" y2="1">
        <stop offset="0" stopColor="#4f46e5" />
        <stop offset="1" stopColor="#2563eb" />
      </linearGradient>
    </defs>
    <rect x="1" y="1" width="30" height="30" rx="8" fill="url(#eco-logo)" />
    <rect x="7" y="8.5" width="11" height="10.5" rx="2" fill="none" stroke="#fff" strokeOpacity=".6" strokeWidth="1.8" />
    <rect x="12" y="12" width="12" height="11.5" rx="2" fill="#fff" />
    <path d="M14.5 15.5h7M14.5 18h5M14.5 20.5h6" stroke="#4f46e5" strokeWidth="1.3" strokeLinecap="round" />
  </svg>
);
