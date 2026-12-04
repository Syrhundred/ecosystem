// Полифиллы — строго первыми, до любого кода, использующего crypto.
import './src/polyfills';

import { registerRootComponent } from 'expo';

import App from './App';

// registerRootComponent вызывает AppRegistry.registerComponent('main', () => App)
// и одинаково работает в Expo Go и в нативной сборке.
registerRootComponent(App);
