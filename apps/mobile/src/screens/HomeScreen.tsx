import type { PeerState, TransferState } from '@ecosystem/client';
import { formatAgo, localizeTransferError, type LangSetting } from '@ecosystem/i18n';
import type { PairingLink } from '@ecosystem/protocol';
import * as DocumentPicker from 'expo-document-picker';
import * as Haptics from 'expo-haptics';
import * as ImagePicker from 'expo-image-picker';
import * as Sharing from 'expo-sharing';
import { useEffect, useRef, useState } from 'react';
import { Alert, Image, Pressable, RefreshControl, ScrollView, StyleSheet, Switch, Text, View } from 'react-native';
import { SafeAreaView } from 'react-native-safe-area-context';

import { nativeModuleLinked } from '../backend';
import { useClient, useClientState } from '../client-context';
import { AddressSheet, OfferSheet, PairingSheet } from '../components/modals';
import { ScannerModal } from '../components/ScannerModal';
import { Button, Dot, Progress, Row, Section, Tile } from '../components/ui';
import { useI18n } from '../i18n';
import { readClipboard } from '../platform';
import { radius, useTheme, type Theme } from '../theme';

type Notice = { kind: 'info' | 'error'; text: string };

function useNow(ms = 10_000) {
  const [now, setNow] = useState(Date.now());
  useEffect(() => {
    const timer = setInterval(() => setNow(Date.now()), ms);
    return () => clearInterval(timer);
  }, [ms]);
  return now;
}

export function HomeScreen() {
  const t = useTheme();
  const { lang, t: s, setting, setLanguage, errorText } = useI18n();
  const client = useClient();
  const state = useClientState();
  const now = useNow();
  const [scanner, setScanner] = useState(false);
  const [addressOpen, setAddressOpen] = useState(false);
  const [notice, setNotice] = useState<Notice | null>(null);
  const noticeTimer = useRef<ReturnType<typeof setTimeout> | null>(null);

  const connected = state.peers.filter((p) => p.status === 'connected');
  const show = (n: Notice) => {
    setNotice(n);
    if (noticeTimer.current) clearTimeout(noticeTimer.current);
    noticeTimer.current = setTimeout(() => setNotice(null), n.kind === 'error' ? 6000 : 3000);
  };
  const guard = (action: () => Promise<unknown>) => () => {
    action().catch((e: unknown) => show({ kind: 'error', text: errorText(e) }));
  };

  const connectLink = (link: PairingLink) => {
    setScanner(false);
    show({ kind: 'info', text: s.connectingTo(link.name || s.aComputer) });
    guard(() => client.connectLink(link))();
  };

  const connectAddress = (address: string) => {
    setAddressOpen(false);
    setScanner(false);
    guard(() => client.connectAddress(address))();
  };

  /** Если подключено несколько компьютеров — спрашиваем, куда отправить. */
  const chooseTarget = (): Promise<PeerState | null> =>
    new Promise((resolve) => {
      if (connected.length === 0) {
        show({ kind: 'error', text: s.noConnectedComputers });
        return resolve(null);
      }
      if (connected.length === 1) return resolve(connected[0]!);
      Alert.alert(s.whereToSend, undefined, [
        ...connected.map((p) => ({ text: p.name, onPress: () => resolve(p) })),
        { text: s.cancel, style: 'cancel' as const, onPress: () => resolve(null) },
      ]);
    });

  const sendClipboard = guard(async () => {
    const content = await readClipboard();
    if (!content) return show({ kind: 'info', text: s.clipboardIsEmpty });
    const n = 'text' in content ? await client.shareText(content.text) : await client.shareImagePng(content.png);
    if (n === 0) return show({ kind: 'error', text: s.noConnectedComputers });
    void Haptics.notificationAsync(Haptics.NotificationFeedbackType.Success);
    show({ kind: 'info', text: n === 1 ? s.sentOne : s.sentMany(n) });
  });

  const sendMedia = guard(async () => {
    const target = await chooseTarget();
    if (!target) return;
    const res = await ImagePicker.launchImageLibraryAsync({ mediaTypes: ['images', 'videos'], allowsMultipleSelection: true, quality: 1 });
    if (res.canceled) return;
    const files = res.assets.map((a, i) => ({
      uri: a.uri,
      name: a.fileName ?? `media-${Date.now()}-${i}.${a.type === 'video' ? 'mov' : 'jpg'}`,
      mime: a.mimeType ?? 'application/octet-stream',
      size: a.fileSize ?? null,
    }));
    await client.sendFiles(target.id, files);
  });

  const sendDocuments = guard(async () => {
    const target = await chooseTarget();
    if (!target) return;
    const res = await DocumentPicker.getDocumentAsync({ multiple: true, copyToCacheDirectory: true });
    if (res.canceled) return;
    await client.sendFiles(
      target.id,
      res.assets.map((a) => ({ uri: a.uri, name: a.name, mime: a.mimeType ?? 'application/octet-stream', size: a.size ?? null })),
    );
  });

  const peerActions = (p: PeerState) =>
    Alert.alert(p.name, p.address ?? undefined, [
      p.status === 'connected'
        ? { text: s.disconnect, onPress: () => client.disconnect(p.id) }
        : { text: s.connect, onPress: () => client.reconnectAll() },
      { text: s.forget, style: 'destructive', onPress: guard(() => client.unpair(p.id)) },
      { text: s.cancel, style: 'cancel' },
    ]);

  const offer = state.offers[0];
  const st = styles(t);
  const langOptions: { value: LangSetting; label: string }[] = [
    { value: 'auto', label: s.langAuto },
    { value: 'en', label: 'English' },
    { value: 'ru', label: 'Русский' },
  ];

  return (
    <SafeAreaView style={st.root} edges={['top', 'left', 'right']}>
      <ScrollView
        contentContainerStyle={st.content}
        refreshControl={<RefreshControl refreshing={false} onRefresh={() => client.reconnectAll()} />}
      >
        <Text style={st.largeTitle}>Ecosystem</Text>
        <Text style={st.subtitle}>
          {state.device.name} · {connected.length > 0 ? s.connectedTo(connected.map((p) => p.name).join(', ')) : s.noConnections}
        </Text>

        <View style={st.tiles}>
          <Tile glyph="⎘" label={s.tileClipboard} onPress={sendClipboard} disabled={connected.length === 0} />
          <Tile glyph="▣" label={s.tilePhotos} onPress={sendMedia} disabled={connected.length === 0} />
          <Tile glyph="⇪" label={s.tileFiles} onPress={sendDocuments} disabled={connected.length === 0} />
        </View>

        <Section title={s.computers}>
          {state.peers.length === 0 ? (
            <View style={st.empty}>
              <Text style={st.emptyTitle}>{s.noComputersTitle}</Text>
              <Text style={st.emptyText}>{s.noComputersText}</Text>
            </View>
          ) : (
            state.peers.map((p, i) => (
              <Row key={p.id} onPress={() => peerActions(p)} last={i === state.peers.length - 1}>
                <View style={[st.avatar, { backgroundColor: p.status === 'connected' ? t.accentSoft : t.surface2 }]}>
                  <Text style={{ fontSize: 18, color: p.status === 'connected' ? t.accent : t.text3 }}>▭</Text>
                </View>
                <View style={st.flex}>
                  <Text style={st.rowTitle} numberOfLines={1}>{p.name}</Text>
                  <Text style={[st.rowMeta, p.error && p.status === 'offline' ? { color: t.danger } : null]} numberOfLines={1}>
                    {p.status === 'offline' && p.error ? errorText({ code: p.errorCode, message: p.error }) : s.status[p.status]}
                  </Text>
                </View>
                <Dot color={p.status === 'connected' ? t.ok : p.status === 'connecting' ? t.warn : t.text3} />
              </Row>
            ))
          )}
          <View style={st.cardFooter}>
            <Button title={s.scanQr} kind="primary" onPress={() => setScanner(true)} style={st.flex} />
          </View>
        </Section>

        <Section
          title={s.clipboard}
          right={
            <View style={st.inline}>
              <Text style={st.switchLabel}>{s.autoCopy}</Text>
              <Switch value={state.autoCopy} onValueChange={(v) => void client.setAutoCopy(v)} />
            </View>
          }
        >
          {state.clipboard.length === 0 ? (
            <Text style={st.muted}>{s.clipboardEmpty(state.autoCopy)}</Text>
          ) : (
            state.clipboard.map((c, i) => (
              <Row
                key={c.id}
                last={i === state.clipboard.length - 1}
                onPress={guard(async () => {
                  await client.copyEntry(c.id);
                  void Haptics.selectionAsync();
                  show({ kind: 'info', text: s.copied });
                })}
              >
                <Text style={{ color: c.direction === 'received' ? t.ok : t.accent, fontSize: 16 }}>{c.direction === 'received' ? '↓' : '↑'}</Text>
                <View style={st.flex}>
                  {c.imageBase64 ? (
                    <Image source={{ uri: `data:image/png;base64,${c.imageBase64}` }} style={st.thumb} resizeMode="cover" />
                  ) : (
                    <Text style={st.clipText} numberOfLines={3}>{c.text ?? '—'}</Text>
                  )}
                  <Text style={st.rowMeta}>
                    {c.peerName ?? s.sent} · {formatAgo(lang, c.at, now)}
                  </Text>
                </View>
              </Row>
            ))
          )}
        </Section>

        {state.transfers.length > 0 && (
          <Section
            title={s.transfers}
            right={
              state.transfers.some((x) => x.state === 'done' || x.state === 'failed') ? (
                <Pressable onPress={() => client.clearFinishedTransfers()} hitSlop={8}>
                  <Text style={{ color: t.accent, fontSize: 14 }}>{s.clear}</Text>
                </Pressable>
              ) : undefined
            }
          >
            {state.transfers.map((x, i) => (
              <TransferRow key={x.id} transfer={x} last={i === state.transfers.length - 1} onCancel={() => client.cancelTransfer(x.id)} />
            ))}
          </Section>
        )}

        <View style={st.langRow}>
          <Text style={st.footer}>{s.language}</Text>
          <View style={[st.segment, { borderColor: t.border }]}>
            {langOptions.map((o) => (
              <Pressable
                key={o.value}
                onPress={() => setLanguage(o.value)}
                accessibilityRole="button"
                accessibilityState={{ selected: setting === o.value }}
                style={[st.segmentItem, setting === o.value && { backgroundColor: t.accent }]}
              >
                <Text style={{ fontSize: 13, color: setting === o.value ? t.onAccent : t.text2 }}>{o.label}</Text>
              </Pressable>
            ))}
          </View>
        </View>
        <Text style={st.footer}>
          {s.fingerprint}: {state.device.fingerprint.match(/.{4}/g)?.join(' ')}
        </Text>
        <Text style={st.footer}>
          {s.engine}: {client.capabilities.kind === 'native' ? s.engineNative : s.engineTs} ·{' '}
          {s.nativeModule}: {nativeModuleLinked ? s.moduleLinked : s.moduleAbsent}
        </Text>
      </ScrollView>

      {notice && (
        <View style={[st.notice, { backgroundColor: notice.kind === 'error' ? t.danger : t.text }]} pointerEvents="none">
          <Text style={{ color: notice.kind === 'error' ? '#fff' : t.bg, fontSize: 15 }}>{notice.text}</Text>
        </View>
      )}

      <ScannerModal
        visible={scanner}
        onScanned={connectLink}
        onManual={() => {
          setScanner(false);
          setAddressOpen(true);
        }}
        onClose={() => setScanner(false)}
      />
      <AddressSheet visible={addressOpen} onSubmit={connectAddress} onClose={() => setAddressOpen(false)} />
      <PairingSheet pairing={state.pairing} onAnswer={(ok) => client.respondPairing(ok)} />
      {!state.pairing && (
        <OfferSheet
          offer={offer}
          onAccept={() => offer && client.acceptOffer(offer.transferId)}
          onReject={() => offer && client.rejectOffer(offer.transferId)}
        />
      )}
    </SafeAreaView>
  );
}

function TransferRow({ transfer: x, last, onCancel }: { transfer: TransferState; last: boolean; onCancel: () => void }) {
  const t = useTheme();
  const { lang, t: s } = useI18n();
  const st = styles(t);
  const title = x.files.length === 1 ? x.files[0] : s.andMore(x.files[0] ?? '', x.files.length - 1);
  const status =
    x.state === 'waiting'
      ? s.waitingComputer
      : x.state === 'active'
        ? s.progress(x.done, x.total)
        : x.state === 'done'
          ? x.direction === 'receive'
            ? s.doneReceive(x.total)
            : s.doneSend(x.total)
          : x.error
            ? localizeTransferError(lang, x.error)
            : s.error;
  const saved = x.saved[0];

  return (
    <Row last={last} onPress={saved ? () => void Sharing.shareAsync(saved.uri) : undefined}>
      <Text style={{ fontSize: 16, color: x.state === 'failed' ? t.danger : x.direction === 'send' ? t.accent : t.ok }}>
        {x.direction === 'send' ? '↑' : '↓'}
      </Text>
      <View style={st.flex}>
        <Text style={st.rowTitle} numberOfLines={1}>{title}</Text>
        {(x.state === 'active' || x.state === 'waiting') && <Progress value={x.total ? x.done / x.total : 0} />}
        <Text style={[st.rowMeta, x.state === 'failed' && { color: t.danger }]} numberOfLines={2}>
          {x.direction === 'send' ? '→' : '←'} {x.peerName} · {status}
        </Text>
      </View>
      {(x.state === 'active' || x.state === 'waiting') && (
        <Pressable onPress={onCancel} hitSlop={10}>
          <Text style={{ color: t.text2 }}>{s.cancel}</Text>
        </Pressable>
      )}
    </Row>
  );
}

const styles = (t: Theme) =>
  StyleSheet.create({
    root: { flex: 1, backgroundColor: t.bg },
    content: { padding: 16, paddingBottom: 48 },
    largeTitle: { fontSize: 34, fontWeight: '800', color: t.text, letterSpacing: -0.5 },
    subtitle: { fontSize: 15, color: t.text2, marginTop: 2 },
    tiles: { flexDirection: 'row', gap: 10, marginTop: 18 },
    flex: { flex: 1 },
    inline: { flexDirection: 'row', alignItems: 'center', gap: 8 },
    switchLabel: { color: t.text2, fontSize: 13 },
    avatar: { width: 40, height: 40, borderRadius: 11, alignItems: 'center', justifyContent: 'center' },
    rowTitle: { fontSize: 16, fontWeight: '600', color: t.text },
    rowMeta: { fontSize: 13, color: t.text2, marginTop: 2 },
    clipText: { fontSize: 15, color: t.text },
    thumb: { width: 120, height: 80, borderRadius: 8, backgroundColor: t.surface2 },
    muted: { color: t.text3, fontSize: 14, padding: 14, lineHeight: 20 },
    empty: { padding: 16, gap: 6 },
    emptyTitle: { fontSize: 16, fontWeight: '600', color: t.text },
    emptyText: { fontSize: 14, color: t.text2, lineHeight: 20 },
    cardFooter: { padding: 12, borderTopWidth: StyleSheet.hairlineWidth, borderTopColor: t.border, flexDirection: 'row' },
    langRow: { marginTop: 28, alignItems: 'center', gap: 8 },
    segment: { flexDirection: 'row', borderWidth: 1, borderRadius: radius.sm, overflow: 'hidden' },
    segmentItem: { paddingHorizontal: 14, paddingVertical: 7 },
    footer: { textAlign: 'center', color: t.text3, fontSize: 12, marginTop: 10, fontVariant: ['tabular-nums'] },
    notice: { position: 'absolute', left: 16, right: 16, bottom: 36, borderRadius: radius.sm, paddingHorizontal: 16, paddingVertical: 12, alignItems: 'center' },
  });
