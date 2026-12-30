import type { ReactNode } from "react";

function Icon({ children }: { children: ReactNode }) {
  return (
    <svg className="icon" viewBox="0 0 20 20" aria-hidden="true" focusable="false">
      {children}
    </svg>
  );
}

export const EyeIcon = () => (
  <Icon>
    <path d="M1.8 10S4.8 4.6 10 4.6 18.2 10 18.2 10 15.2 15.4 10 15.4 1.8 10 1.8 10Z" />
    <circle cx="10" cy="10" r="2.4" />
  </Icon>
);

export const SealIcon = () => (
  <Icon>
    <path d="M2.2 5h15.6v10.4H2.2z" />
    <path d="M2.2 5l7.8 6 7.8-6" />
  </Icon>
);

export const CopyIcon = () => (
  <Icon>
    <path d="M7 7h9.5v9.5H7z" />
    <path d="M13 7V3.5H3.5V13H7" />
  </Icon>
);

export const FlipIcon = () => (
  <Icon>
    <path d="M6 3v13M2.8 12.8 6 16l3.2-3.2M14 17V4M10.8 7.2 14 4l3.2 3.2" />
  </Icon>
);

export const CloseIcon = () => (
  <Icon>
    <path d="M4.5 4.5l11 11M15.5 4.5l-11 11" />
  </Icon>
);

export const CheckIcon = () => (
  <Icon>
    <path d="M3.5 10.5l4.2 4.2L16.5 5.8" />
  </Icon>
);

export const ThemeIcon = () => (
  <Icon>
    <circle cx="10" cy="10" r="7" />
    <path d="M10 3a7 7 0 0 1 0 14z" fill="currentColor" />
  </Icon>
);

export const LinkIcon = () => (
  <Icon>
    <path d="M8 4H4v12h12v-4M11.5 3.5h5v5M16.5 3.5 9 11" />
  </Icon>
);

export const OverviewIcon = () => (
  <Icon>
    <path d="M3 3h6v6H3zM11 3h6v6h-6zM3 11h6v6H3zM11 11h6v6h-6z" />
  </Icon>
);

export const SendIcon = () => (
  <Icon>
    <path d="M5 15 15 5M7 5h8v8" />
  </Icon>
);

export const ReceiveIcon = () => (
  <Icon>
    <path d="M15 5 5 15M5 7v8h8" />
  </Icon>
);

export const ShieldIcon = () => (
  <Icon>
    <path d="M10 2.5 16.5 5v4.5c0 4-2.7 6.7-6.5 8-3.8-1.3-6.5-4-6.5-8V5z" />
    <path d="M10 6.5v6M7.5 10l2.5 2.5 2.5-2.5" />
  </Icon>
);

export const UnshieldIcon = () => (
  <Icon>
    <path d="M10 2.5 16.5 5v4.5c0 4-2.7 6.7-6.5 8-3.8-1.3-6.5-4-6.5-8V5z" />
    <path d="M10 13V7M7.5 9.5 10 7l2.5 2.5" />
  </Icon>
);

export const SwapIcon = () => (
  <Icon>
    <path d="M3 7h13M12.8 3.8 16 7l-3.2 3.2M17 13.5H4M7.2 10.3 4 13.5l3.2 3.2" />
  </Icon>
);

export const ConnectIcon = () => (
  <Icon>
    <path d="M7 2.5v4M13 2.5v4M5 6.5h10V10a5 5 0 0 1-10 0zM10 15v3" />
  </Icon>
);

export const AccountsIcon = () => (
  <Icon>
    <circle cx="10" cy="6.8" r="3.3" />
    <path d="M3.5 17c.6-3.4 3.1-5 6.5-5s5.9 1.6 6.5 5" />
  </Icon>
);

export const ActivityIcon = () => (
  <Icon>
    <path d="M2.5 10.5h3.4L8.2 4.5l3.8 11 2.2-5h3.3" />
  </Icon>
);

export const SettingsIcon = () => (
  <Icon>
    <path d="M3 6h7M14 6h3M3 14h3M10 14h7" />
    <circle cx="12" cy="6" r="2" />
    <circle cx="8" cy="14" r="2" />
  </Icon>
);

export const LockIcon = () => (
  <Icon>
    <path d="M4.5 9h11v8h-11zM7 9V6a3 3 0 0 1 6 0v3" />
  </Icon>
);

export const SidebarIcon = () => (
  <Icon>
    <path d="M2.5 4h15v12h-15zM7.5 4v12" />
  </Icon>
);

export const MenuIcon = () => (
  <Icon>
    <path d="M3 5.5h14M3 10h14M3 14.5h14" />
  </Icon>
);

export const BackIcon = () => (
  <Icon>
    <path d="M12.5 4 6.5 10l6 6" />
  </Icon>
);

export const ChevronIcon = () => (
  <Icon>
    <path d="M7.5 4l6 6-6 6" />
  </Icon>
);

export const EyeOffIcon = () => (
  <Icon>
    <path d="M1.8 10S4.8 4.6 10 4.6 18.2 10 18.2 10 15.2 15.4 10 15.4 1.8 10 1.8 10ZM3.5 16.5l13-13" />
  </Icon>
);

export const RefreshIcon = () => (
  <Icon>
    <path d="M16.5 10a6.5 6.5 0 1 1-2-4.7M15 2.5v3.2h-3.2" />
  </Icon>
);
