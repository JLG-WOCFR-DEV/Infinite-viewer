import * as stylex from '@stylexjs/stylex';

export const photoChromeStyles = stylex.create({
  overlay: {
    position: 'absolute',
    inset: 0,
    pointerEvents: 'none',
  },
  fade: {
    opacity: 0,
    transitionProperty: 'opacity',
    transitionDuration: '160ms',
    ':hover': { opacity: 1 },
    ':focus-within': { opacity: 1 },
    '@media (hover: none)': { opacity: 1 },
    '@media (prefers-reduced-motion: reduce)': { transitionDuration: '0ms' },
  },
});
