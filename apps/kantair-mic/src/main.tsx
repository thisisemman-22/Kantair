import '@kantair/ui/tokens.css';
import './App.css';
import React from 'react';
import ReactDOM from 'react-dom/client';
import { ErrorBoundary } from '@kantair/ui';
import { App } from './App';

ReactDOM.createRoot(document.getElementById('root')!).render(
  <React.StrictMode>
    <ErrorBoundary appName="Kantair Mic">
      <App />
    </ErrorBoundary>
  </React.StrictMode>,
);
