import { useColorScheme } from 'react-native';

const light = {
  bg: '#f2f3f7',
  surface: '#ffffff',
  surface2: '#f6f7fa',
  border: '#e3e5ea',
  text: '#1c1f26',
  text2: '#5d6472',
  text3: '#8b92a0',
  accent: '#4f46e5',
  accentSoft: '#eef0ff',
  onAccent: '#ffffff',
  ok: '#16a34a',
  okSoft: '#e7f6ec',
  warn: '#d97706',
  danger: '#dc2626',
  dangerSoft: '#fdecec',
  overlay: 'rgba(10,12,20,0.45)',
};

const dark: typeof light = {
  bg: '#0e1015',
  surface: '#1a1d24',
  surface2: '#22262e',
  border: '#2c313b',
  text: '#e8eaef',
  text2: '#a7adba',
  text3: '#767d8b',
  accent: '#818cf8',
  accentSoft: '#252a45',
  onAccent: '#0f1020',
  ok: '#22c55e',
  okSoft: '#16291d',
  warn: '#f59e0b',
  danger: '#f87171',
  dangerSoft: '#3a1f22',
  overlay: 'rgba(0,0,0,0.6)',
};

export type Theme = typeof light;

export function useTheme(): Theme {
  return useColorScheme() === 'dark' ? dark : light;
}

export const radius = { sm: 10, md: 14, lg: 20 };
