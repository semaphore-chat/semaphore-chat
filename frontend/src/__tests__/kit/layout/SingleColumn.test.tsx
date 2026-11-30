import { describe, expect, it } from 'vitest';
import { screen, within } from '@testing-library/react';
import { SingleColumn, TextField } from '../../../kit';
import { renderWithKit } from '../../test-utils/renderWithKit';

function SignIn({ width }: { width?: 'form' | 'wide' } = {}) {
  return (
    <SingleColumn
      title="Sign in"
      brand="Semaphore"
      lead="Welcome back"
      footer={<a href="/register">Create an account</a>}
      width={width}
    >
      <TextField label="Email" value="" onChange={() => {}} />
    </SingleColumn>
  );
}

describe('SingleColumn', () => {
  it('is one main named by its h1', () => {
    renderWithKit(<SignIn />);
    const main = screen.getByRole('main', { name: 'Sign in' });
    expect(screen.getAllByRole('main')).toHaveLength(1);
    expect(within(main).getByRole('heading', { level: 1, name: 'Sign in' })).toBeInTheDocument();
    expect(within(main).getByLabelText('Email')).toBeInTheDocument();
  });

  it('leaves the footer out when it is not given', () => {
    const withoutFooter = renderWithKit(
      <SingleColumn title="Reset your password">
        <p>We will send you a link.</p>
      </SingleColumn>,
    );
    expect(withoutFooter.container.querySelector('footer')).toBeNull();
    withoutFooter.unmount();

    const withFooter = renderWithKit(
      <SingleColumn title="Reset your password" footer={<a href="/sign-in">Back to sign in</a>}>
        <p>We will send you a link.</p>
      </SingleColumn>,
    );
    expect(screen.getByRole('link', { name: 'Back to sign in' })).toBeInTheDocument();
    expect(withFooter.container.querySelector('footer')).not.toBeNull();
  });

  it('caps the column at the form width by default and reports "wide" on it', () => {
    const form = renderWithKit(<SignIn />);
    expect(screen.getByRole('main')).toHaveAttribute('data-width', 'form');
    expect(form.container.querySelector('[data-width="form"]')).toBe(screen.getByRole('main'));
    form.unmount();

    renderWithKit(<SignIn width="wide" />);
    expect(screen.getByRole('main')).toHaveAttribute('data-width', 'wide');
  });

  it('marks the visible scroll region as the toast anchor, not the column inside it', () => {
    renderWithKit(<SignIn />);
    expect(screen.getByRole('main')).not.toHaveAttribute('data-kit-toast-anchor');
    expect(screen.getByRole('main').parentElement).toHaveAttribute('data-kit-toast-anchor', '');
  });
});
