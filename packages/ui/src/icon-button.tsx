import { Tooltip } from '@base-ui/react/tooltip';
import * as stylex from '@stylexjs/stylex';
import type { ButtonHTMLAttributes, ReactNode } from 'react';

import { viewerTokens } from './tokens.stylex';

type IconButtonProps = Omit<ButtonHTMLAttributes<HTMLButtonElement>, 'children'> & {
  readonly label: string;
  readonly icon: ReactNode;
  readonly active?: boolean;
};

const styles = stylex.create({
  trigger: {
    width: 32,
    height: 32,
    display: 'inline-flex',
    alignItems: 'center',
    justifyContent: 'center',
    border: 0,
    borderRadius: viewerTokens.radiusSmall,
    backgroundColor: 'transparent',
    color: viewerTokens.textMuted,
    cursor: 'pointer',
    transition: 'background-color 120ms ease, color 120ms ease, border-color 120ms ease',
    ':hover': {
      backgroundColor: viewerTokens.surfaceRaised,
      color: viewerTokens.text,
    },
    ':focus-visible': {
      outline: `2px solid ${viewerTokens.focus}`,
      outlineOffset: 1,
    },
    ':disabled': {
      opacity: 0.4,
      cursor: 'default',
    },
  },
  active: {
    backgroundColor: viewerTokens.surfaceSelected,
    color: viewerTokens.accentInk,
    ':hover': {
      backgroundColor: viewerTokens.surfaceSelected,
      color: viewerTokens.accentInk,
    },
  },
  positioner: {
    zIndex: 100,
  },
  popup: {
    maxWidth: 220,
    padding: '6px 8px',
    border: `1px solid ${viewerTokens.border}`,
    borderRadius: viewerTokens.radiusSmall,
    backgroundColor: viewerTokens.surfaceRaised,
    color: viewerTokens.text,
    fontFamily: viewerTokens.fontSans,
    fontSize: viewerTokens.fontSizeBody,
    lineHeight: 1.35,
    boxShadow: '0 8px 24px rgb(0 0 0 / 28%)',
    transformOrigin: 'var(--transform-origin)',
    transition: 'opacity 90ms ease, transform 90ms ease',
    opacity: 1,
    transform: 'scale(1)',
    ':is([data-starting-style], [data-ending-style])': {
      opacity: 0,
      transform: 'scale(0.98)',
    },
  },
});

export function IconButton({ label, icon, active, className, disabled, ...buttonProps }: IconButtonProps) {
  const generatedClassName = stylex.props(styles.trigger, active === true && styles.active).className;
  const mergedClassName = className ? `${generatedClassName ?? ''} ${className}`.trim() : generatedClassName;

  return (
    <Tooltip.Root disabled={disabled}>
      <Tooltip.Trigger
        {...buttonProps}
        disabled={disabled}
        render={<button disabled={disabled} aria-label={label} aria-pressed={active} />}
        aria-label={label}
        aria-pressed={active}
        className={mergedClassName}
      >
        {icon}
      </Tooltip.Trigger>
      <Tooltip.Portal>
        <Tooltip.Positioner sideOffset={8} className={stylex.props(styles.positioner).className}>
          <Tooltip.Popup data-testid="icon-button-tooltip" className={stylex.props(styles.popup).className}>
            {label}
          </Tooltip.Popup>
        </Tooltip.Positioner>
      </Tooltip.Portal>
    </Tooltip.Root>
  );
}
