<template>
  <div class="scene" aria-hidden="true">
    <div class="sun" />
    <svg viewBox="0 0 1440 600" preserveAspectRatio="none">
      <defs>
        <linearGradient id="water" x2="0" y2="1">
          <stop stop-color="#ffd7bd" />
          <stop offset=".26" stop-color="#b4aadf" />
          <stop offset=".67" stop-color="#746fa9" />
          <stop offset="1" stop-color="#494977" />
        </linearGradient>
        <linearGradient id="ridge" x2="0" y2="1">
          <stop stop-color="#7c7cb6" />
          <stop offset="1" stop-color="#b1a1cc" />
        </linearGradient>
        <linearGradient id="shore" x2="0" y2="1">
          <stop stop-color="#444878" />
          <stop offset="1" stop-color="#6c6799" />
        </linearGradient>
        <pattern id="ripples" width="387" height="73" patternUnits="userSpaceOnUse">
          <path
            fill="#fbe3ef"
            opacity=".4"
            d="m31 8 56-1 46 1-60 1zM115 3h30l-7 1zM190 16l81-1-18 2zM272 30l69-2 44 2-70 1zM23 47l103-2 68 2-110 1zM7 31h76l-41 1zM228 43h44l-16 1zM285 58l51-1 28 1-61 1zM100 64l38-2 70 2-70 1z"
          />
        </pattern>
        <path id="gull" d="M0 0q6 0 10 5 4-7 14-8-10 3-13 12Q6 2 0 0" />
      </defs>
      <g fill="#fff4ec" opacity=".6">
        <path
          d="M0 125q52-3 98 3l111 5-76 1 15 3-148-4zm0 26 91 1-91 3zm1440-69-127 8 28 1-137 7 236-3zm-9 36-146 7 66 1-180 6 260-5z"
        />
        <path d="M0 205l89 1 46 4 142 4-174 2-103-4zm1060-12 162-5 29-4 189-4v7l-202 6z" />
      </g>
      <g class="gulls" fill="#655780">
        <use href="#gull" transform="translate(223 152) rotate(-8)" />
        <use href="#gull" transform="translate(267 133) scale(.7) rotate(12)" />
        <use href="#gull" transform="translate(277 169) scale(.54)" />
      </g>
      <path
        fill="#ccb4d1"
        d="M0 202l60 26 18-3 59 17 102 48 47-12 34 4 40-16 54 10 49-12 136 52 331 14 84-66 52-9 33-18 52 15 48-12 68 21 73-50 30-4 70-34v227H0Z"
      />
      <path
        fill="url(#ridge)"
        d="M0 185c38 4 69 47 118 52l20 11 51 7 41 23 94 25 48 1 119 46 400-7 136-29 98-3 66-30 80-10 36-14 54-35 42-9 37-20v207H0Z"
      />
      <path
        fill="#7474a9"
        d="M0 228l31 9 51 30 48 6 27 14 33 4 19 9 29 3 48 22 109 13 34 28-429 9zm1440 11-95 18-37 24-75 12-64 30-104 7-68 40 443 8z"
      />
      <path fill="url(#water)" d="M0 360h1440v240H0z" />
      <path
        fill="url(#shore)"
        d="M0 255l70 24 51 26 35 6 26 10 59 10 38 15 51 15 39 7-369 3zm1440 12-43 22-65 17-80 36-63 12-58 14 309 4z"
      />
      <path
        fill="#504e81"
        opacity=".48"
        d="M0 368h358l-75 9-57 1-151 26L0 431zm1440 2-290-2 38 6 39 1 80 17 80 8 53 13z"
      />
      <path fill="url(#ripples)" d="M0 361h1440v239H0z" />
      <path
        fill="#393c68"
        d="M0 293l41 25 33 13 46 22 31 5 29 12 65 11-116 3-129 9zm1440 25-35 17-44 12-39 15-79 12 58 2 139 11z"
      />
      <path
        fill="#ffe6cb"
        opacity=".78"
        d="m1060 380 128-1-50 3zm36 7h121l-61 2zm8 11 91-2-28 3zm-18 14 111-1-101 3zm44 9h108l-85 3zm-40 21 85-1-19 3zm65 13h68l-40 2z"
      />
    </svg>
    <svg class="boat" viewBox="0 0 90 130">
      <path fill="#282944" d="M7 92q34 4 76-1l-11 11H20zM44 7h2v86h-2z" />
      <path fill="#fff4dd" d="M42 13 12 86l30 2z" />
      <path fill="#e4d4ec" d="M42 13 23 72l19-8z" />
      <path fill="#fef1db" d="M49 29q22 23 28 56l-28 3z" />
      <path fill="#c7b7df" d="m49 29 13 40-13 19z" />
      <path opacity=".6" fill="#464274" d="m11 105 61-1-4 3-49 2zm18 10 38-3-7 4zm9 8 15-2-2 3z" />
    </svg>
  </div>
</template>

<style scoped>
  .scene {
    position: absolute;
    inset: auto 0 0;
    height: 600px;
    z-index: -1;
    background: linear-gradient(var(--sky), #e6dff8 21%, #fdd8d1 45%, #ffe5c8 61%);
    pointer-events: none;
  }
  .scene::after {
    content: '';
    position: absolute;
    inset: 0;
    background: var(--night, transparent);
  }
  :global(.dark .scene) {
    --night: linear-gradient(var(--sky), #191739e6 23%, #34235355 52%, #18173596);
  }
  .sun {
    position: absolute;
    top: 30%;
    left: 81%;
    width: clamp(64px, 7vw, 116px);
    aspect-ratio: 1;
    transform: translate(-50%, -50%);
    background: #fff9df;
    border-radius: 50%;
    box-shadow: 0 0 64px 20px #fff3c585;
  }
  :global(.dark .scene .sun) {
    z-index: 1;
    opacity: 0.88;
    box-shadow: 0 0 48px 6px #ffddb966;
  }
  svg {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
  }
  .boat {
    inset: auto 13% 21% auto;
    width: clamp(48px, 5.2vw, 94px);
    height: auto;
  }
  @media (max-width: 64rem) {
    .sun {
      left: 90%;
    }
    .boat {
      right: 6%;
    }
  }
  @media (max-width: 48rem) {
    .gulls {
      display: none;
    }
    .scene {
      height: 510px;
    }
    .boat {
      bottom: 5%;
      right: 3%;
      width: 36px;
    }
    .sun {
      top: 31%;
      width: 42px;
    }
  }
  @media (max-width: 23rem) {
    .boat {
      display: none;
    }
  }
</style>
