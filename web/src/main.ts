// Copyright (c) 2026 the Sarita project authors
//
// The entry point: the design tokens, the base styles and the application shell.
import { mount } from 'svelte';
import App from './App.svelte';
import './styles/tokens.css';
import './styles/base.css';

const target = document.getElementById('app');
if (target) {
  mount(App, { target });
}
