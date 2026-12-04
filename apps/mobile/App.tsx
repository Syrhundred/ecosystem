import { StatusBar } from 'expo-status-bar';
import { ActivityIndicator, StyleSheet, View } from 'react-native';
import { SafeAreaProvider } from 'react-native-safe-area-context';

import { ClientProvider } from './src/client-context';
import { I18nProvider } from './src/i18n';
import { HomeScreen } from './src/screens/HomeScreen';
import { useTheme } from './src/theme';

function Loading() {
  const t = useTheme();
  return (
    <View style={[styles.center, { backgroundColor: t.bg }]}>
      <ActivityIndicator color={t.accent} />
    </View>
  );
}

export default function App() {
  return (
    <SafeAreaProvider>
      <I18nProvider>
        <StatusBar style="auto" />
        <ClientProvider fallback={<Loading />}>
          <HomeScreen />
        </ClientProvider>
      </I18nProvider>
    </SafeAreaProvider>
  );
}

const styles = StyleSheet.create({ center: { flex: 1, alignItems: 'center', justifyContent: 'center' } });
