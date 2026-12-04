import { parsePairingLink, type PairingLink } from '@ecosystem/protocol';
import { CameraView, useCameraPermissions } from 'expo-camera';
import * as Haptics from 'expo-haptics';
import { useRef, useState } from 'react';
import { Modal, StyleSheet, Text, View } from 'react-native';
import { SafeAreaView } from 'react-native-safe-area-context';

import { useI18n } from '../i18n';
import { radius } from '../theme';
import { Button } from './ui';

export function ScannerModal({ visible, onScanned, onManual, onClose }: {
  visible: boolean;
  onScanned: (link: PairingLink) => void;
  onManual: () => void;
  onClose: () => void;
}) {
  const { t } = useI18n();
  const [permission, requestPermission] = useCameraPermissions();
  const [hint, setHint] = useState<string | null>(null);
  // Камера присылает один и тот же код много раз в секунду.
  const handled = useRef(false);

  return (
    <Modal visible={visible} animationType="slide" presentationStyle="fullScreen" onRequestClose={onClose} onShow={() => (handled.current = false)}>
      <View style={styles.root}>
        {permission?.granted ? (
          <CameraView
            style={StyleSheet.absoluteFill}
            facing="back"
            barcodeScannerSettings={{ barcodeTypes: ['qr'] }}
            onBarcodeScanned={({ data }) => {
              if (handled.current) return;
              const link = parsePairingLink(data);
              if (!link) return setHint(t.notEcosystemQr);
              handled.current = true;
              void Haptics.notificationAsync(Haptics.NotificationFeedbackType.Success);
              onScanned(link);
            }}
          />
        ) : (
          <View style={styles.center}>
            <Text style={styles.permissionText}>{t.cameraPermission}</Text>
            <Button title={t.allowCamera} kind="primary" onPress={() => void requestPermission()} />
          </View>
        )}

        <SafeAreaView style={styles.overlay} pointerEvents="box-none">
          <Text style={styles.title}>{t.scanTitle}</Text>
          <Text style={styles.subtitle}>{t.scanSubtitle}</Text>
          <View style={styles.frame} pointerEvents="none" />
          {hint && <Text style={styles.hint}>{hint}</Text>}
          <View style={styles.bottom}>
            <Button title={t.enterManually} onPress={onManual} style={styles.flex} />
            <Button title={t.close} onPress={onClose} style={styles.flex} />
          </View>
        </SafeAreaView>
      </View>
    </Modal>
  );
}

const styles = StyleSheet.create({
  root: { flex: 1, backgroundColor: '#000' },
  center: { flex: 1, alignItems: 'center', justifyContent: 'center', padding: 32, gap: 20 },
  permissionText: { color: '#fff', fontSize: 17, textAlign: 'center', lineHeight: 24 },
  overlay: { position: 'absolute', top: 0, left: 0, right: 0, bottom: 0, alignItems: 'center', paddingHorizontal: 20 },
  title: { color: '#fff', fontSize: 22, fontWeight: '700', marginTop: 24 },
  subtitle: { color: 'rgba(255,255,255,0.75)', fontSize: 15, marginTop: 6, textAlign: 'center' },
  frame: { width: 250, height: 250, marginTop: 40, borderRadius: radius.lg, borderWidth: 3, borderColor: 'rgba(255,255,255,0.9)' },
  hint: { color: '#fff', marginTop: 16, backgroundColor: 'rgba(0,0,0,0.55)', paddingHorizontal: 12, paddingVertical: 6, borderRadius: 8, overflow: 'hidden' },
  bottom: { position: 'absolute', bottom: 40, left: 20, right: 20, flexDirection: 'row', gap: 10 },
  flex: { flex: 1 },
});
