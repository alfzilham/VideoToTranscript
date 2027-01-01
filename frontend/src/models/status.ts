/** Job states as the API reports them, with what the user is told. */
export interface JobState {
  label: string;
  /** The job will not change any more. */
  terminal: boolean;
  /** Why there is no result, when there is none. */
  failure: string | null;
}

const running = (label: string): JobState => ({ label, terminal: false, failure: null });
const stopped = (label: string, failure: string | null): JobState => ({ label, terminal: true, failure });

const COMMON: Record<string, JobState> = {
  queued: running("Menunggu antrean..."),
  done: stopped("Selesai", null),
};

const TRANSCRIPTION: Record<string, JobState> = {
  ...COMMON,
  preparing: running("Menyiapkan..."),
  downloading: running("Mengunduh video..."),
  extracting: running("Mengekstrak audio..."),
  transcribing: running("Mentranskripsi..."),
  cancelling: running("Membatalkan..."),
  error: stopped("Gagal memproses", "Proses transkripsi gagal."),
  cancelled: stopped("Dibatalkan", "Pekerjaan dibatalkan."),
  interrupted: stopped("Terputus", "Pekerjaan terputus karena aplikasi dimulai ulang. Kirim kembali sumbernya."),
};

const DOWNLOAD: Record<string, JobState> = {
  ...COMMON,
  downloading: running("Mengunduh"),
  muxing: running("Menggabungkan video dan audio"),
  validating: running("Memvalidasi"),
  error: stopped("Gagal", "Unduhan gagal."),
  cancelled: stopped("Dibatalkan", "Unduhan dibatalkan."),
  interrupted: stopped("Terputus", "Unduhan terputus karena aplikasi dimulai ulang. Periksa URL lagi."),
};

export const transcriptionState = (status: string): JobState => TRANSCRIPTION[status] ?? running(status);
export const downloadState = (status: string): JobState => DOWNLOAD[status] ?? running(status);

/** The label with the place in the queue while the job waits. */
export const queueLabel = (state: JobState, position: number | null | undefined): string =>
  position ? `${state.label} (posisi ${position})` : state.label;
