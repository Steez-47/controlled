import { TitleBar } from './components/TitleBar';
import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import App from './App';
import './index.css';

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    {window.controlledDesktop && <TitleBar />}
    <App />
  </StrictMode>,
);
