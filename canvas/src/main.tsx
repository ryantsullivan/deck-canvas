import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import '@canvas/design/styles.css';
import './canvas.css';
import { keepTheme } from '@canvas/design';
import { App } from './App';

keepTheme();
const root = document.getElementById('root');
if (root) {
  createRoot(root).render(
    <StrictMode>
      <App />
    </StrictMode>,
  );
}
