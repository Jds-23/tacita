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
