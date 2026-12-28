import type { TourTexts, WelcomeText } from '../api';
import { TAB } from '../components/episode/phase';

/**
 * The page help tours: the "?" in the nav bar walks through the important
 * parts of a host page, one step after another. Targets are `data-tour`
 * marks on the page; a step whose target is not on the page is skipped.
 */
export type Side = 'top' | 'right' | 'bottom' | 'left';

export interface TourStep {
  /** No target: a box in the middle of the dark page. */
  target?: string;
  title: string;
  text: string;
  /** Where the bubble goes; it flips when there is no room. */
  side: Side;
  /** The welcome box of a host's first visit: "Not now" or "Show me around". */
  welcome?: boolean;
  /** In the round badge; "?" when not set. */
  emoji?: string;
}

export interface Tour {
  /** "Dashboard · step 2 of 6" */
  page: string;
  steps: TourStep[];
}

const at = (mark: string) => `[data-tour="${mark}"]`;

/** Every tour starts with what the page (or step) is for, with no part lit. */
const intro = (text: string, title = 'What this page is for'): TourStep => ({
  title,
  text,
  side: 'bottom',
});

/** The start message: the box a host sees on their first visit to the Dashboard. */
export const WELCOME = {
  emoji: '👋',
  title: 'Hi {name}!',
  text: 'Welcome to Moafunk. Here you book your show dates, do the soundcheck, go live and share your episodes. Want a short look around?',
};

/** The start message with an admin's edits; `{name}` is the user's name. */
export function welcomeStep(name: string, edit: WelcomeText = {}): TourStep {
  const fill = (v: string) => v.replace(/\{name\}/g, name);
  return {
    emoji: edit.emoji || WELCOME.emoji,
    title: fill(edit.title || WELCOME.title),
    text: fill(edit.text || WELCOME.text),
    side: 'bottom',
    welcome: true,
  };
}

/** The "?" in the nav bar: there before the page has loaded. */
export const HELP_TARGET = at('help');

/** Every tour ends on the "?" itself. */
const HELP: TourStep = {
  target: HELP_TARGET,
  title: 'Help any time',
  text: 'That was this page. Press ? on any page to see its tour again.',
  side: 'bottom',
};

const tab = (i: number) => at(`episode-tab-${i}`);

/** The tour of each step of the episode bar, by tab index; the step's ? starts it. */
export const STEP_TOURS = [
  'show-detail:soundcheck',
  'show-detail:on-air',
  'show-detail:recording',
] as const;

/** By route name, or `<route name>:<variant>` for a page with more than one tour. */
export const TOURS: Record<string, Tour> = {
  dashboard: {
    page: 'Dashboard',
    steps: [
      intro(
        'Your start page: who is on air now, your next show, the episodes of all shows and all hosts.'
      ),
      {
        target: at('on-air'),
        title: 'On air',
        text: 'Who is live right now and how many people listen. When nobody streams, it shows the next show.',
        side: 'bottom',
      },
      {
        target: at('next-show'),
        title: 'My next show',
        text: 'Your next booked episode. Open it for the soundcheck, the Instagram posts and Go Live. With nothing booked, book the next episode here, or start a new show.',
        side: 'bottom',
      },
      {
        target: at('episodes'),
        title: 'Episodes',
        text: 'Past and upcoming episodes of all shows. Switch with Past / Upcoming, page with the arrows.',
        side: 'top',
      },
      {
        target: at('hosts'),
        title: 'Hosts',
        text: 'All hosts and admins. Click a name to open the profile.',
        side: 'left',
      },
      HELP,
    ],
  },
  'show-detail': {
    page: 'Episode',
    steps: [
      intro(
        'Everything for one episode: do the soundcheck, go live, then check the recording and the Instagram posts. The small ? on each step explains that step.'
      ),
      {
        target: at('episode'),
        title: 'This episode',
        text: 'Name, date and time of the episode. Edit the details or cancel the booking here.',
        side: 'bottom',
      },
      // The arrow boxes only: the parts of each card have the step's own tour (its ?).
      {
        target: tab(TAB.soundcheck),
        title: 'Soundcheck',
        text: 'Step 1, before the show: check your sound, or upload your set for a pre-recorded show. The yellow step is the one to do now.',
        side: 'bottom',
      },
      {
        target: tab(TAB.onAir),
        title: 'On air',
        text: 'Step 2, your show. Live: Go Live at your start time, then the live panel. Pre-recorded: your set plays by itself.',
        side: 'bottom',
      },
      {
        target: tab(TAB.recording),
        title: 'Recording',
        text: 'Step 3, after the show: the recording, SoundCloud and the snippets for Instagram.',
        side: 'bottom',
      },
      {
        target: tab(TAB.instagram),
        title: 'Instagram',
        text: 'A story before the show, a story while you are on air, a post after. Click the box to set them up.',
        side: 'bottom',
      },
      HELP,
    ],
  },
  // The ? on each step of the bar: the parts of that step's card (STEP_TOURS).
  'show-detail:soundcheck': {
    page: 'Soundcheck',
    steps: [
      intro(
        'Before the show: check that your sound reaches the listeners, or upload your set for a pre-recorded show.',
        'What this step is for'
      ),
      {
        target: at('studio-input'),
        title: 'Audio input',
        text: 'Your sound card or mixer, picked here when the Studio is open. The gain below sets how loud it is sent.',
        side: 'bottom',
      },
      {
        target: at('studio-level'),
        title: 'Level',
        text: 'How loud your input is. Keep it out of the red.',
        side: 'bottom',
      },
      {
        target: at('studio-checks'),
        title: 'Checks',
        text: 'Test music and mic. Server and return feed check that listeners really hear you. Run test again repeats them.',
        side: 'top',
      },
      {
        target: at('set-file'),
        title: 'Your set',
        text: 'Upload your set before air time. Replace file swaps it for another one.',
        side: 'top',
      },
    ],
  },
  'show-detail:on-air': {
    page: 'On air',
    steps: [
      intro(
        'Your show. Live: Go Live at your start time, then watch your time and sound and chat with your listeners. Pre-recorded: your set plays by itself.',
        'What this step is for'
      ),
      {
        target: at('broadcast'),
        title: 'Your show',
        text: 'Before the start it counts down, then Go Live starts the stream. While you are live: time on air, recording, the waveform and the time left.',
        side: 'bottom',
      },
      {
        target: at('end-episode'),
        title: 'End Episode',
        text: 'Stops the stream when your show is done. It asks once more first.',
        side: 'bottom',
      },
      {
        target: at('live-audio'),
        title: 'Audio',
        text: 'Your live level and what listeners hear. If your audio input goes away, pick it again here.',
        side: 'right',
      },
      {
        target: at('live-connection'),
        title: 'Connection',
        text: 'Is your internet fast enough? Keep the upload line above the dashed line. Auto lowers the upload quality when the buffer grows.',
        side: 'right',
      },
      {
        target: at('live-chat'),
        title: 'Live chat',
        text: 'Chat with your listeners.',
        side: 'left',
      },
    ],
  },
  'show-detail:recording': {
    page: 'Recording',
    steps: [
      intro(
        'After the show: pick the file for SoundCloud, upload it, and place snippets for the Instagram post.',
        'What this step is for'
      ),
      {
        target: at('rec-file'),
        title: 'File',
        text: 'Pick what goes to SoundCloud: the show recording or your own file. Listen to it, or cut it with Edit recording.',
        side: 'bottom',
      },
      {
        target: at('rec-soundcloud'),
        title: 'SoundCloud',
        text: 'Upload the file as a private track, then set its title and cover and make it public.',
        side: 'bottom',
      },
      {
        target: at('rec-instagram'),
        title: 'Snippets',
        text: 'Place short parts of your recording for the Instagram post after the show.',
        side: 'top',
      },
    ],
  },
  // Another host's episode: the page names the variant (see the tour store).
  'show-detail:view': {
    page: 'Episode',
    steps: [
      intro(
        'Another host’s episode: see when it airs and where it stands. Only its hosts can change it or go live.'
      ),
      {
        target: at('episode'),
        title: 'This episode',
        text: 'Show, date, time and mode, and its hosts. A host’s name opens their profile.',
        side: 'bottom',
      },
      {
        target: at('listen-player'),
        title: 'Now',
        text: 'Not on air yet, or On air now: Listen live opens the stream. After the show the recording plays here.',
        side: 'bottom',
      },
      {
        target: at('listen-went'),
        title: 'Where it stands',
        text: 'Its mode, its SoundCloud track and the Instagram posts that went out.',
        side: 'top',
      },
      HELP,
    ],
  },
  'show-detail:listen': {
    page: 'Episode',
    steps: [
      intro(
        'Another host’s finished episode: listen to it and see where it went. Only its hosts can change it.'
      ),
      {
        target: at('episode'),
        title: 'This episode',
        text: 'Show, date, time and mode, and its hosts. A host’s name opens their profile.',
        side: 'bottom',
      },
      {
        target: at('listen-player'),
        title: 'Recording',
        text: 'Play the episode; click the waveform to jump. Open on SoundCloud shows when the track is public.',
        side: 'bottom',
      },
      {
        target: at('listen-went'),
        title: 'Where it went',
        text: 'How long it was on air, its SoundCloud track and the Instagram posts that went out.',
        side: 'top',
      },
      HELP,
    ],
  },
  shows: {
    page: 'Shows',
    steps: [
      intro(
        'Every Moafunk show in one place: yours on top, the other hosts’ shows below. Open a show to see its episodes, book the next date, or start a new show.'
      ),
      {
        target: at('my-shows'),
        title: 'My Shows',
        text: 'The shows you run or co-host. Click a card to open the Show page with all its episodes. No show yet? Create Show starts your first one.',
        side: 'bottom',
      },
      {
        target: at('show-soon'),
        title: 'Next date',
        text: 'When your next episode is: Today, Tomorrow or in n days.',
        side: 'right',
      },
      {
        target: at('show-facts'),
        title: 'Facts',
        text: 'Next episode, rhythm and hosts of the show at a glance.',
        side: 'right',
      },
      {
        target: at('book-slot'),
        title: 'Book Slot',
        text: 'Pick a date for the next episode. Free dates follow the rhythm of the show.',
        side: 'right',
      },
      {
        target: at('other-shows'),
        title: 'Other Shows',
        text: 'The shows of the other hosts, most episodes first. Open one to see its episodes; only its hosts can change it.',
        side: 'top',
      },
      {
        target: at('new-show'),
        title: 'New show',
        text: 'Start another show with its own cover, rhythm and hosts.',
        side: 'bottom',
      },
      HELP,
    ],
  },
  playlists: {
    page: 'Playlists',
    steps: [
      intro('The music between the shows. One playlist plays at a time, when nobody is live.'),
      {
        target: at('pl-card'),
        title: 'A playlist',
        text: 'How it plays, what it holds and how much it plays this week. Add tracks puts music in, Book schedule gives it a time in the week. A click on the card opens it.',
        side: 'right',
      },
      {
        target: at('pl-new'),
        title: 'New playlist',
        text: 'Make a playlist and add your tracks. Every host can do this.',
        side: 'bottom',
      },
      HELP,
    ],
  },
  playlist: {
    page: 'Playlist',
    steps: [
      intro('One playlist: its tracks, how they play and when.'),
      {
        target: at('pl-tabs'),
        title: 'Three tabs',
        text: 'Tracks has the music, When it plays the week, Jingles the clips between the tracks. The small line in each tab sums it up.',
        side: 'bottom',
      },
      {
        target: at('pl-tracks'),
        title: 'Tracks',
        text: 'All tracks of this playlist. A variant is a part of them: pick a tab to see or change it. Linked tracks come from another playlist. ▶ plays one here, only for you. × removes a track.',
        side: 'right',
      },
      {
        target: at('pl-shuffle'),
        title: 'Shuffle',
        text: 'Each tab has its own Shuffle. On: mixed. Off: from top to bottom; in All tracks you drag them into order.',
        side: 'bottom',
      },
      {
        target: at('pl-add-tracks'),
        title: 'Add tracks',
        text: 'Upload files or whole folders, add tracks from the track library, or link another playlist.',
        side: 'bottom',
      },
      HELP,
    ],
  },
  'playlist-jingles': {
    page: 'Playlist',
    steps: [
      intro('The jingles of this playlist: if, how often and which ones play.'),
      {
        target: at('pl-jingles-how'),
        title: 'How jingles play',
        text: 'Jingles on or off here, how often, and if new jingles get a tick here by themselves. Every change acts at once.',
        side: 'bottom',
      },
      {
        target: at('pl-jingles-all'),
        title: 'All jingles',
        text: 'One list for all playlists. A tick says if a jingle plays here. × deletes it for every playlist.',
        side: 'top',
      },
      {
        target: at('pl-jingles-add'),
        title: 'Add jingles',
        text: 'Pick audio files or drop them on the table. One file is one jingle.',
        side: 'bottom',
      },
      HELP,
    ],
  },
  'playlist-when': {
    page: 'Playlist',
    steps: [
      intro('When this playlist plays. The rest of the station is less bright.'),
      {
        target: at('pl-week'),
        title: 'The week',
        text: 'Click a free hour to plan this playlist there, or its own time to change or drag it. Another playlist or a show: share its time or find the next free one.',
        side: 'right',
      },
      {
        target: at('pl-add'),
        title: 'Plan a time',
        text: 'Set the time, how long, how often, the days and the variant here. Add time starts at the next free hour.',
        side: 'left',
      },
      HELP,
    ],
  },
  schedule: {
    page: 'Timetable',
    steps: [
      intro(
        'Everything on air: episodes, replays and playlist times. A live show always goes first.'
      ),
      {
        target: at('schedule-shows'),
        title: 'Filter',
        text: 'Switch episodes, replays and playlists on or off. Only mine keeps the episodes of your own Shows.',
        side: 'bottom',
      },
      {
        target: at('pl-week'),
        title: 'The week',
        text: 'Pink is a Show: bright for an episode, dark for a replay. Violet is a playlist. Gray stripes are the standard playlist, if an admin picked one; else the hour is empty and off air. Click a block to see it.',
        side: 'right',
      },
      {
        target: at('pl-add'),
        title: 'Add to the week',
        text: 'Click a free hour in the week. Here you pick a playlist, its days and its time, every week or only once.',
        side: 'left',
      },
      HELP,
    ],
  },
  'admin-playlist-settings': {
    page: 'Playlist settings',
    steps: [
      intro('Playlist settings for the whole station.'),
      {
        target: at('pl-set-empty'),
        title: 'Empty hours',
        text: 'The standard playlist plays whenever no playlist is planned.',
        side: 'bottom',
      },
      {
        target: at('pl-set-new'),
        title: 'New playlists',
        text: 'How a new playlist starts. Each playlist can change it later.',
        side: 'bottom',
      },
      {
        target: at('pl-set-jingles'),
        title: 'Jingles',
        text: 'Turn jingles on or off for each playlist; the pencil opens its Jingles tab. Below: how new playlists start.',
        side: 'bottom',
      },
      {
        target: at('pl-tracks'),
        title: 'All jingles',
        text: 'One list for all playlists, in the order for playlists with Shuffle off. Hosts add jingles on a playlist.',
        side: 'top',
      },
      {
        target: at('pl-set-all'),
        title: 'All playlists',
        text: 'Fade, loudness and artist spacing count for every playlist.',
        side: 'top',
      },
      HELP,
    ],
  },
  'admin-track-library': {
    page: 'Track library',
    steps: [
      intro('Every audio file of the playlists, stored once.'),
      {
        target: at('lib-search'),
        title: 'Search',
        text: 'Find a track by title or artist. Not used shows the tracks no playlist has.',
        side: 'bottom',
      },
      {
        target: at('lib-used'),
        title: 'Used in',
        text: 'The playlists that have the track. Removing it from a playlist keeps the file here.',
        side: 'bottom',
      },
      {
        target: at('lib-delete'),
        title: 'Delete',
        text: 'Deleting a track asks first. If playlists still have it, the warning names them.',
        side: 'top',
      },
      HELP,
    ],
  },
  'show-series': {
    page: 'Show',
    steps: [
      intro(
        'One show: its cover, rhythm and hosts, and all its episodes. Book the next date or open an episode here.'
      ),
      {
        target: at('on-air-strip'),
        title: 'On air now',
        text: 'Who is live right now. It only shows while someone is on air.',
        side: 'bottom',
      },
      {
        target: at('show-head'),
        title: 'The show',
        text: 'Cover, name, rhythm and hosts. Click a host to see their profile. On your own show, Edit changes it.',
        side: 'bottom',
      },
      {
        target: at('schedule'),
        title: 'Schedule',
        text: 'The next episodes and free dates. Pick a date to see it below, then open the episode or book the date.',
        side: 'top',
      },
      {
        target: at('list-switch'),
        title: 'Upcoming / Past',
        text: 'Switch to Past to see the episodes that already ran.',
        side: 'left',
      },
      {
        target: at('book-another'),
        title: 'Book another date',
        text: 'Book the next episode of your show.',
        side: 'bottom',
      },
      HELP,
    ],
  },
  'show-create': {
    page: 'New Show',
    steps: [
      intro('Start a new show. A show is your series: you book its episodes after this.'),
      {
        target: at('cover'),
        title: 'Cover',
        text: 'The image of your show. Click or drop an image here. Every show needs one.',
        side: 'right',
      },
      {
        target: at('hosts'),
        title: 'Hosts',
        text: 'Add the people who host the show with you.',
        side: 'bottom',
      },
      {
        target: at('rhythm'),
        title: 'Rhythm, day and time',
        text: 'How often, on which day and when the show runs. Book Slot then proposes dates that fit.',
        side: 'top',
      },
      {
        target: at('pick-first-date'),
        title: 'Pick first date',
        text: 'Saves the show and opens Book Slot for its first episode. Cover and name are needed.',
        side: 'top',
      },
      HELP,
    ],
  },
  'show-book': {
    page: 'Book Slot',
    steps: [
      intro('Book the next episode of your show, or upload the set of a pre-recorded one.'),
      {
        target: at('when'),
        title: 'When',
        text: 'Proposals are dates that fit your rhythm, Now starts a show at once. Calendar shows every day.',
        side: 'bottom',
      },
      {
        target: at('book-mode'),
        title: 'Live or pre-recorded',
        text: 'Live: you stream at that time from the Studio. Pre-recorded: you upload your set before.',
        side: 'top',
      },
      {
        target: at('book-button'),
        title: 'Book',
        text: 'Books the date and opens the episode.',
        side: 'top',
      },
      {
        target: at('upload-set'),
        title: 'Your set',
        text: 'Drop your MP3 or WAV file here, then press Save file.',
        side: 'bottom',
      },
      HELP,
    ],
  },
  'show-announce': {
    page: 'Announcement',
    steps: [
      intro('The Instagram post of your episode: image, text, people and when it goes out.'),
      {
        target: at('post-image'),
        title: 'Image and text',
        text: 'Pick the episode cover or a photo. Write the headline on the image and the caption under the post.',
        side: 'right',
      },
      {
        target: at('post-snippets'),
        title: 'Snippets',
        text: 'Short parts of your recording. They become video slides of the post.',
        side: 'right',
      },
      {
        target: at('post-people'),
        title: 'People',
        text: 'Collaborators get an invite to show the post on their own profile. Tag people to name them.',
        side: 'right',
      },
      {
        target: at('post-when'),
        title: 'When',
        text: 'When the post goes out. Click it to pick another time.',
        side: 'right',
      },
      {
        target: at('post-preview'),
        title: 'Preview',
        text: 'How the post looks on Instagram. Until it goes out you can still change or cancel it.',
        side: 'left',
      },
      HELP,
    ],
  },
  'show-edit-recording': {
    page: 'Edit recording',
    steps: [
      intro(
        'Cut your recording: set where your set starts and ends, then fix the volume. The original stays as it is.'
      ),
      {
        target: at('er-wave'),
        title: 'Waveform',
        text: 'Your whole recording. Zoom in, click to move the playhead and press Play to listen.',
        side: 'bottom',
      },
      {
        target: at('er-tabs'),
        title: 'Start & end, Volume',
        text: 'Two steps: first cut the set, then fix loud or quiet parts.',
        side: 'top',
      },
      {
        target: at('er-footer'),
        title: 'Apply edit',
        text: 'Saves the cut recording. Discard throws your changes away.',
        side: 'top',
      },
      HELP,
    ],
  },
  'stream-live': {
    page: 'Studio',
    steps: [
      intro('Your studio: pick your audio input, check your sound, then go live.'),
      {
        target: at('go-live'),
        title: 'Go Live',
        text: 'Counts down to your start. At start time it turns into Go Live: press it when the soundcheck is done.',
        side: 'bottom',
      },
      {
        target: at('studio-level'),
        title: 'Level',
        text: 'How loud your input is. Keep it out of the red.',
        side: 'bottom',
      },
      {
        target: at('studio-input'),
        title: 'Audio input',
        text: 'Pick your sound card or mixer here. The gain below sets how loud it is sent.',
        side: 'bottom',
      },
      {
        target: at('studio-checks'),
        title: 'Soundcheck',
        text: 'Test music and mic. Server and return feed check that listeners really hear you.',
        side: 'top',
      },
      HELP,
    ],
  },
  'stream-on-air': {
    page: 'Studio',
    steps: [
      intro(
        'Your show on air: watch your time and your sound, talk in the chat, and end the episode when you are done.'
      ),
      {
        target: at('broadcast'),
        title: 'On air',
        text: "Time on air, recording, the show's waveform and how much time is left.",
        side: 'bottom',
      },
      {
        target: at('end-episode'),
        title: 'End Episode',
        text: 'Stops the stream when your show is done. It asks once more first.',
        side: 'bottom',
      },
      {
        target: at('live-audio'),
        title: 'Audio',
        text: 'Your live level and what listeners hear. If your audio input goes away, pick it again here.',
        side: 'right',
      },
      {
        target: at('live-connection'),
        title: 'Connection',
        text: 'Is your internet fast enough? Keep the upload line above the dashed line. Auto lowers the upload quality when the buffer grows.',
        side: 'right',
      },
      {
        target: at('live-chat'),
        title: 'Live chat',
        text: 'Chat with your listeners.',
        side: 'left',
      },
      {
        target: at('prerec-waiting'),
        title: 'Your set',
        text: 'Your pre-recorded set starts by itself at show time.',
        side: 'bottom',
      },
      HELP,
    ],
  },
  profile: {
    page: 'Profile',
    steps: [
      intro(
        'Your profile: your photo, your shows, a few words about you and your links. Other hosts see it.'
      ),
      {
        target: at('edit-profile'),
        title: 'Edit profile',
        text: 'Change your photo, name, text, sound and links. Empty fields stay hidden.',
        side: 'bottom',
      },
      {
        target: at('about-you'),
        title: 'About you',
        text: 'Your photo and name, your links and who you host with.',
        side: 'right',
      },
      {
        target: at('profile-shows'),
        title: 'Shows',
        text: 'Your shows. Click one to open its page.',
        side: 'top',
      },
      HELP,
    ],
  },
  'profile-view': {
    page: 'Profile',
    steps: [
      intro('Another host’s profile: who they are, their shows and their links.'),
      {
        target: at('about-you'),
        title: 'About',
        text: 'Their photo and name, their links and who they host with.',
        side: 'right',
      },
      {
        target: at('profile-shows'),
        title: 'Shows',
        text: 'Their shows. Click one to open its page.',
        side: 'top',
      },
      HELP,
    ],
  },
  'change-password': {
    page: 'Password',
    steps: [
      intro('Choose a new password for your account.'),
      {
        target: at('password-form'),
        title: 'New password',
        text: 'Type the new password twice, then save it.',
        side: 'bottom',
      },
      HELP,
    ],
  },
};

/** How the admin edits name a step: its target, or `intro` for the box in the middle. */
export const stepKey = (step: TourStep) => step.target ?? 'intro';

/**
 * The tour with an admin's edits (Configuration › Help tours): new titles and texts,
 * inactive steps left out. Null when the tour, or every step, is inactive.
 */
export function withTexts(tour: Tour, edits: TourTexts[string] | undefined): Tour | null {
  if (!edits) return tour;
  if (edits.off) return null;
  const steps = tour.steps.flatMap((step) => {
    const edit = edits.steps?.[stepKey(step)];
    if (!edit) return [step];
    if (edit.off) return [];
    return [{ ...step, title: edit.title || step.title, text: edit.text || step.text }];
  });
  return steps.length > 0 ? { ...tour, steps } : null;
}

/** Hosts and admins: guests get other pages on these routes. */
export function tourFor(
  routeName: unknown,
  role: string | undefined,
  texts: TourTexts = {}
): Tour | null {
  if (!role || role === 'guest' || typeof routeName !== 'string') return null;
  const tour = TOURS[routeName];
  return tour ? withTexts(tour, texts[routeName]) : null;
}

export interface Box {
  top: number;
  left: number;
  width: number;
  height: number;
}

export interface Placement {
  top: number;
  left: number;
  side: Side;
  /** Where the notch sits along the bubble's edge, in px. */
  notch: number;
}

const GAP = 18;
const MARGIN = 12;
const OPPOSITE: Record<Side, Side> = { top: 'bottom', bottom: 'top', left: 'right', right: 'left' };
const clamp = (v: number, lo: number, hi: number) => Math.max(lo, Math.min(v, Math.max(lo, hi)));

/** Room for the bubble on each side of the target. */
function room(t: Box, view: { width: number; height: number }): Record<Side, number> {
  return {
    top: t.top,
    bottom: view.height - t.top - t.height,
    left: t.left,
    right: view.width - t.left - t.width,
  };
}

/**
 * The bubble next to the target, on its own side if it fits, else the
 * opposite one, else the side with the most room. It stays in the viewport.
 */
export function place(
  t: Box,
  pop: { width: number; height: number },
  view: { width: number; height: number },
  side: Side
): Placement {
  const free = room(t, view);
  const need = (s: Side) => (s === 'top' || s === 'bottom' ? pop.height : pop.width) + GAP + MARGIN;
  const order: Side[] = [side, OPPOSITE[side]];
  let pick = order.find((s) => free[s] >= need(s));
  if (!pick) {
    pick = (Object.keys(free) as Side[]).reduce((a, b) =>
      free[b] - need(b) > free[a] - need(a) ? b : a
    );
  }
  const cx = t.left + t.width / 2;
  const cy = t.top + t.height / 2;
  if (pick === 'top' || pick === 'bottom') {
    const left = clamp(cx - pop.width / 2, MARGIN, view.width - pop.width - MARGIN);
    const raw = pick === 'bottom' ? t.top + t.height + GAP : t.top - GAP - pop.height;
    return {
      side: pick,
      left,
      top: clamp(raw, MARGIN, view.height - pop.height - MARGIN),
      notch: clamp(cx - left, 24, pop.width - 24),
    };
  }
  const top = clamp(cy - pop.height / 2, MARGIN, view.height - pop.height - MARGIN);
  const raw = pick === 'right' ? t.left + t.width + GAP : t.left - GAP - pop.width;
  return {
    side: pick,
    top,
    left: clamp(raw, MARGIN, view.width - pop.width - MARGIN),
    notch: clamp(cy - top, 24, pop.height - 24),
  };
}
