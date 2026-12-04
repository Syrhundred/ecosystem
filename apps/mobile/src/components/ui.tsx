import type { ReactNode } from 'react';
import { ActivityIndicator, Pressable, StyleSheet, Text, View, type StyleProp, type ViewStyle } from 'react-native';

import { radius, useTheme } from '../theme';

export function Section({ title, right, children }: { title: string; right?: ReactNode; children: ReactNode }) {
  const t = useTheme();
  return (
    <View style={styles.section}>
      <View style={styles.sectionHeader}>
        <Text style={[styles.sectionTitle, { color: t.text2 }]}>{title.toUpperCase()}</Text>
        {right}
      </View>
      <View style={[styles.card, { backgroundColor: t.surface, borderColor: t.border }]}>{children}</View>
    </View>
  );
}

export function Row({ children, onPress, onLongPress, last }: {
  children: ReactNode;
  onPress?: () => void;
  onLongPress?: () => void;
  last?: boolean;
}) {
  const t = useTheme();
  return (
    <Pressable
      onPress={onPress}
      onLongPress={onLongPress}
      disabled={!onPress && !onLongPress}
      style={({ pressed }) => [
        styles.row,
        !last && { borderBottomWidth: StyleSheet.hairlineWidth, borderBottomColor: t.border },
        pressed && { backgroundColor: t.surface2 },
      ]}
    >
      {children}
    </Pressable>
  );
}

type ButtonKind = 'primary' | 'secondary' | 'ghost' | 'danger';

export function Button({ title, onPress, kind = 'secondary', disabled, loading, icon, style }: {
  title: string;
  onPress: () => void;
  kind?: ButtonKind;
  disabled?: boolean;
  loading?: boolean;
  icon?: ReactNode;
  style?: StyleProp<ViewStyle>;
}) {
  const t = useTheme();
  const palette: Record<ButtonKind, { bg: string; fg: string; border: string }> = {
    primary: { bg: t.accent, fg: t.onAccent, border: t.accent },
    secondary: { bg: t.surface, fg: t.text, border: t.border },
    ghost: { bg: 'transparent', fg: t.accent, border: 'transparent' },
    danger: { bg: t.dangerSoft, fg: t.danger, border: t.dangerSoft },
  };
  const c = palette[kind];
  return (
    <Pressable
      onPress={onPress}
      disabled={disabled || loading}
      accessibilityRole="button"
      style={({ pressed }) => [
        styles.button,
        { backgroundColor: c.bg, borderColor: c.border, opacity: disabled ? 0.45 : pressed ? 0.75 : 1 },
        style,
      ]}
    >
      {loading ? <ActivityIndicator color={c.fg} /> : icon}
      <Text style={[styles.buttonText, { color: c.fg }]}>{title}</Text>
    </Pressable>
  );
}

/** Крупная кнопка-плитка для быстрых действий. */
export function Tile({ label, glyph, onPress, disabled }: { label: string; glyph: string; onPress: () => void; disabled?: boolean }) {
  const t = useTheme();
  return (
    <Pressable
      onPress={onPress}
      disabled={disabled}
      accessibilityRole="button"
      accessibilityLabel={label}
      style={({ pressed }) => [
        styles.tile,
        { backgroundColor: t.surface, borderColor: t.border, opacity: disabled ? 0.45 : pressed ? 0.7 : 1 },
      ]}
    >
      <View style={[styles.tileGlyph, { backgroundColor: t.accentSoft }]}>
        <Text style={{ fontSize: 20, color: t.accent }}>{glyph}</Text>
      </View>
      <Text style={[styles.tileLabel, { color: t.text }]} numberOfLines={1}>
        {label}
      </Text>
    </Pressable>
  );
}

export function Dot({ color }: { color: string }) {
  return <View style={[styles.dot, { backgroundColor: color }]} />;
}

export function Progress({ value }: { value: number }) {
  const t = useTheme();
  return (
    <View style={[styles.progress, { backgroundColor: t.surface2, borderColor: t.border }]}>
      <View style={[styles.progressBar, { backgroundColor: t.accent, width: `${Math.round(value * 100)}%` }]} />
    </View>
  );
}

const styles = StyleSheet.create({
  section: { marginTop: 22 },
  sectionHeader: { flexDirection: 'row', justifyContent: 'space-between', alignItems: 'center', marginBottom: 8, paddingHorizontal: 4 },
  sectionTitle: { fontSize: 12.5, fontWeight: '700', letterSpacing: 0.6 },
  card: { borderRadius: radius.md, borderWidth: StyleSheet.hairlineWidth, overflow: 'hidden' },
  row: { paddingHorizontal: 14, paddingVertical: 12, flexDirection: 'row', alignItems: 'center', gap: 12 },
  button: {
    minHeight: 46,
    paddingHorizontal: 18,
    borderRadius: radius.sm,
    borderWidth: 1,
    flexDirection: 'row',
    alignItems: 'center',
    justifyContent: 'center',
    gap: 8,
  },
  buttonText: { fontSize: 16, fontWeight: '600' },
  tile: { flex: 1, alignItems: 'center', gap: 8, paddingVertical: 14, borderRadius: radius.md, borderWidth: StyleSheet.hairlineWidth },
  tileGlyph: { width: 42, height: 42, borderRadius: 12, alignItems: 'center', justifyContent: 'center' },
  tileLabel: { fontSize: 13, fontWeight: '600' },
  dot: { width: 9, height: 9, borderRadius: 5 },
  progress: { height: 6, borderRadius: 3, overflow: 'hidden', borderWidth: StyleSheet.hairlineWidth, marginTop: 6 },
  progressBar: { height: '100%', borderRadius: 3 },
});
