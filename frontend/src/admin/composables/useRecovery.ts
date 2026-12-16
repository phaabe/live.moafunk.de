import { ref } from 'vue';
import { recoveryApi, type RecoveryStatus } from '../api/recovery';

export function useRecovery() {
  const loading = ref(false);
  const error = ref('');
  const message = ref('');
  const status = ref<RecoveryStatus | null>(null);

  async function run(action: () => Promise<void>): Promise<boolean> {
    if (loading.value) return false;
    loading.value = true;
    error.value = '';
    message.value = '';
    try {
      await action();
      return true;
    } catch (cause) {
      error.value = cause instanceof Error ? cause.message : 'Please try again.';
      return false;
    } finally {
      loading.value = false;
    }
  }

  const load = () =>
    run(async () => {
      status.value = await recoveryApi.status();
    });
  const enroll = (email: string, password: string) =>
    run(async () => {
      await recoveryApi.enroll(email, password);
      message.value = `We sent a link to ${email}. Open it to confirm the email. Until then the old email stays.`;
    });
  const request = (email: string) =>
    run(async () => {
      const response = await recoveryApi.request(email);
      message.value = response.message;
    });
  const verify = (token: string) =>
    run(async () => {
      await recoveryApi.verify(token);
      message.value = 'Email confirmed.';
    });
  const complete = (token: string, password: string) =>
    run(async () => {
      await recoveryApi.complete(token, password);
      message.value = 'Password changed. Sign in with your username and new password.';
    });

  return { loading, error, message, status, load, enroll, request, verify, complete };
}
