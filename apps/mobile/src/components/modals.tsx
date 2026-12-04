import type { OfferState, PairingPromptState } from '@ecosystem/client';
import { formatBytes, formatCode } from '@ecosystem/i18n';
import { useState, type ReactNode } from 'react';
import { KeyboardAvoidingView, Modal, Platform, StyleSheet, Text, TextInput, View } from 'react-native';

import { useI18n } from '../i18n';
import { radius, useTheme } from '../theme';
import { Button } from './ui';

/** Нижний лист (bottom sheet) поверх затемнения. */
export function Sheet({ visible, children, onRequestClose }: { visible: boolean; children: ReactNode; onRequestClose?: () => void }) {
  const t = useTheme();
  return (
    <Modal visible={visible} transparent animationType="slide" onRequestClose={onRequestClose}>
      <KeyboardAvoidingView behavior={Platform.OS === 'ios' ? 'padding' : undefined} style={[styles.backdrop, { backgroundColor: t.overlay }]}>
        <View style={[styles.sheet, { backgroundColor: t.surface }]}>
          <View style={[styles.grabber, { backgroundColor: t.border }]} />
          {children}
        </View>
      </KeyboardAvoidingView>
    </Modal>
  );
}

export function PairingSheet({ pairing, onAnswer }: { pairing: PairingPromptState | null; onAnswer: (ok: boolean) => void }) {
  const t = useTheme();
  const { t: s } = useI18n();
  return (
    <Sheet visible={!!pairing} onRequestClose={() => onAnswer(false)}>
      {pairing && (
        <>
          <Text style={[styles.title, { color: t.text }]}>{s.pairing(pairing.name)}</Text>
          <Text style={[styles.text, { color: t.text2 }]}>
            {s.pairingCheck}
            <Text style={{ fontWeight: '700', color: t.text }}>{s.sameCode}</Text>:
          </Text>
          <View style={[styles.codeBox, { backgroundColor: t.surface2, borderColor: t.border }]}>
            <Text style={[styles.code, { color: t.text }]} selectable accessibilityLabel={s.codeLabel(pairing.code)}>
              {formatCode(pairing.code)}
            </Text>
          </View>
          <Text style={[styles.fine, { color: t.text3 }]}>{s.pairingWarning(pairing.address)}</Text>
          {/* Кнопки без фокуса по умолчанию: случайное нажатие не должно спаривать. */}
          <View style={styles.actions}>
            <Button title={s.codesDiffer} onPress={() => onAnswer(false)} style={styles.flex} />
            <Button title={s.codesMatch} kind="primary" onPress={() => onAnswer(true)} style={styles.flex} />
          </View>
        </>
      )}
    </Sheet>
  );
}

export function OfferSheet({ offer, onAccept, onReject }: { offer: OfferState | undefined; onAccept: () => void; onReject: () => void }) {
  const t = useTheme();
  const { lang, t: s } = useI18n();
  const shown = offer?.files.slice(0, 5) ?? [];
  return (
    <Sheet visible={!!offer} onRequestClose={onReject}>
      {offer && (
        <>
          <Text style={[styles.title, { color: t.text }]}>{s.offerTitle(offer.fromName, offer.files.length)}</Text>
          <Text style={[styles.text, { color: t.text2 }]}>{formatBytes(lang, offer.totalSize)}</Text>
          <View style={[styles.files, { borderColor: t.border }]}>
            {shown.map((f, i) => (
              <View key={i} style={[styles.fileRow, i > 0 && { borderTopWidth: StyleSheet.hairlineWidth, borderTopColor: t.border }]}>
                <Text style={[styles.fileName, { color: t.text }]} numberOfLines={1}>{f.name}</Text>
                <Text style={{ color: t.text3 }}>{formatBytes(lang, f.size)}</Text>
              </View>
            ))}
            {offer.files.length > shown.length && (
              <Text style={[styles.fileRow, { color: t.text3 }]}>{s.moreFiles(offer.files.length - shown.length)}</Text>
            )}
          </View>
          <View style={styles.actions}>
            <Button title={s.decline} onPress={onReject} style={styles.flex} />
            <Button title={s.accept} kind="primary" onPress={onAccept} style={styles.flex} />
          </View>
        </>
      )}
    </Sheet>
  );
}

export function AddressSheet({ visible, onSubmit, onClose }: { visible: boolean; onSubmit: (address: string) => void; onClose: () => void }) {
  const t = useTheme();
  const { t: s } = useI18n();
  const [address, setAddress] = useState('');
  return (
    <Sheet visible={visible} onRequestClose={onClose}>
      <Text style={[styles.title, { color: t.text }]}>{s.addressTitle}</Text>
      <Text style={[styles.text, { color: t.text2 }]}>{s.addressHint}</Text>
      <TextInput
        value={address}
        onChangeText={setAddress}
        placeholder="192.168.1.15:47001"
        placeholderTextColor={t.text3}
        autoCapitalize="none"
        autoCorrect={false}
        keyboardType="numbers-and-punctuation"
        autoFocus
        style={[styles.input, { color: t.text, backgroundColor: t.surface2, borderColor: t.border }]}
        onSubmitEditing={() => address.trim() && onSubmit(address.trim())}
      />
      <View style={styles.actions}>
        <Button title={s.cancel} onPress={onClose} style={styles.flex} />
        <Button title={s.connectButton} kind="primary" disabled={!address.trim()} onPress={() => onSubmit(address.trim())} style={styles.flex} />
      </View>
    </Sheet>
  );
}

const styles = StyleSheet.create({
  backdrop: { flex: 1, justifyContent: 'flex-end' },
  sheet: { borderTopLeftRadius: radius.lg, borderTopRightRadius: radius.lg, padding: 22, paddingBottom: 40 },
  grabber: { alignSelf: 'center', width: 40, height: 5, borderRadius: 3, marginBottom: 16, marginTop: -8 },
  title: { fontSize: 21, fontWeight: '700' },
  text: { fontSize: 15.5, marginTop: 8, lineHeight: 21 },
  fine: { fontSize: 13, marginTop: 14, lineHeight: 18 },
  codeBox: { marginTop: 18, paddingVertical: 20, borderRadius: radius.md, borderWidth: StyleSheet.hairlineWidth, alignItems: 'center' },
  code: { fontSize: 44, fontWeight: '700', letterSpacing: 6, fontVariant: ['tabular-nums'], fontFamily: Platform.select({ ios: 'Menlo', default: 'monospace' }) },
  actions: { flexDirection: 'row', gap: 10, marginTop: 22 },
  flex: { flex: 1 },
  files: { marginTop: 14, borderWidth: StyleSheet.hairlineWidth, borderRadius: radius.sm },
  fileRow: { flexDirection: 'row', justifyContent: 'space-between', gap: 12, paddingHorizontal: 12, paddingVertical: 10 },
  fileName: { flex: 1, fontSize: 15 },
  input: { marginTop: 16, height: 50, borderRadius: radius.sm, borderWidth: 1, paddingHorizontal: 14, fontSize: 17 },
});
