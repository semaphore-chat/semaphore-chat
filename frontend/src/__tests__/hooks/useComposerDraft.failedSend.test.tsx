/** Text put back after failed sends: in the order sent, never overwriting anything. */
import { describe, it, expect, beforeEach } from 'vitest';
import { act, renderHook } from '@testing-library/react';
import { beginComposerSend, clearComposerDrafts, useComposerDraft } from '../../hooks/useComposerDraft';

const render = () => renderHook(() => useComposerDraft('channel:order'));

describe('beginComposerSend', () => {
  beforeEach(() => clearComposerDrafts());

  it('keeps several failed texts in the order they were sent, whatever order they fail in', () => {
    const hook = render();
    const failFirst = beginComposerSend('channel:order');
    const failSecond = beginComposerSend('channel:order');
    const failThird = beginComposerSend('channel:order');
    act(() => hook.result.current[1]('draft'));

    act(() => failSecond('two'));
    act(() => failThird('three'));
    act(() => failFirst('one'));

    expect(hook.result.current[0]).toBe('one\ntwo\nthree\ndraft');
  });

  it('keeps them all with no composer mounted', () => {
    const failFirst = beginComposerSend('channel:order');
    const failSecond = beginComposerSend('channel:order');
    failSecond('two');
    failFirst('one');

    expect(render().result.current[0]).toBe('one\ntwo');
  });
});
