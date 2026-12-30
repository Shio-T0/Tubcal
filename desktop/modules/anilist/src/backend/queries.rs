//! Selections shared by the desktop views. Expand common fields at compile
//! time so all clients use the same schema for their cards and thread rows.

macro_rules! media_fields {
    () => {
        r#"
id idMal type title { romaji english native }
coverImage { large extraLarge color }
bannerImage description(asHtml: false) format status episodes duration genres averageScore
  popularity favourites season seasonYear startDate { year month day }
endDate { year month day }
source(version: 3) countryOfOrigin isAdult studios(isMain: true) {
  nodes { id name }
}
trailer { id site thumbnail }
nextAiringEpisode { episode airingAt }
mediaListEntry { id status score progress }
"#
    };
}
pub const MEDIA_FIELDS: &str = media_fields!();

macro_rules! read_media_fields {
    () => {
        r#"
id idMal type format status title { romaji english native }
synonyms coverImage { large extraLarge color }
bannerImage chapters volumes genres averageScore popularity countryOfOrigin isAdult startDate
  { year month day }
externalLinks { site url type language }
"#
    };
}
pub const READ_MEDIA_FIELDS: &str = read_media_fields!();

macro_rules! thread_row_fields {
    () => {
        r#"
id title body(asHtml:false) replyCount viewCount likeCount isLiked isSubscribed repliedAt
  createdAt isSticky isLocked categories { id name }
mediaCategories {
  id title { romaji english }
  coverImage { large }
}
user {
  id name avatar { large }
  donatorTier options { profileColor }
}
replyUser {
  id name avatar { large }
  donatorTier options { profileColor }
}
"#
    };
}
pub const THREAD_ROW_FIELDS: &str = thread_row_fields!();

pub const VIEWER: &str = r#"
query {
  Viewer {
    id name avatar { large }
    siteUrl donatorTier options { profileColor }
    mediaListOptions {
      scoreFormat animeList { customLists advancedScoring advancedScoringEnabled }
    }
  }
}
"#;

// Only the two counts, badge and first fifteen avatars appear in Social.
pub const SOCIAL_SIDEBAR: &str = r#"
query ($id:Int!) {
  Viewer { id unreadNotificationCount }
  circle: Page(perPage:15) {
    pageInfo { total }
    following(userId:$id, sort:[USERNAME]) {
      id name avatar { large } options { profileColor }
    }
  }
  fans: Page(perPage:1) {
    pageInfo { total }
    followers(userId:$id) { id }
  }
}
"#;

pub const VIEWER_SETTINGS: &str = r#"
query {
  Viewer {
    id name siteUrl about(asHtml:false) bannerImage avatar { large }
    donatorTier donatorBadge options {
      titleLanguage airingNotifications profileColor staffNameLanguage
        restrictMessagesToFollowing activityMergeTime timezone notificationOptions {
        type enabled }
      disabledListActivity { type disabled }
    }
    mediaListOptions {
      scoreFormat rowOrder animeList {
        customLists advancedScoring advancedScoringEnabled
          splitCompletedSectionByFormat sectionOrder
      }
    }
  }
}
"#;

pub const DELETE_CUSTOM_LIST: &str = r#"
mutation ($n:String) {
  DeleteCustomList(customList:$n, type:ANIME) { deleted }
}
"#;

pub const GENRE_COLLECTION: &str = r#"
query {
  GenreCollection MediaTagCollection { name category isAdult }
}
"#;

pub const MEDIA: &str = concat!(
    r#"
query ($id:Int) {
  Media(id:$id, type:ANIME) {
"#,
    media_fields!(),
    r#"
 isFavourite mediaListEntry {
      id repeat notes startedAt { year month day }
      completedAt { year month day }
      private hiddenFromStatusLists customLists(asArray:true) advancedScores updatedAt
        createdAt
    }
    tags { name rank isMediaSpoiler }
    staff(sort:[RELEVANCE, ID], perPage:25) {
      edges {
        role node {
          id name { userPreferred native }
          image { large }
        }
      }
    }
    rankings { rank type allTime season year }
    characters(sort:[ROLE, RELEVANCE, ID], perPage:24) {
      edges {
        role node {
          id name { userPreferred native }
          image { large }
          favourites
        }
        voiceActorRoles(sort:[RELEVANCE, ID]) {
          roleNotes dubGroup voiceActor {
            id name { userPreferred native }
            image { large }
            languageV2 favourites
          }
        }
      }
    }
    relations {
      edges {
        relationType node {
"#,
    media_fields!(),
    r#"
 }
      }
    }
    recommendations(sort:RATING_DESC, perPage:12) {
      nodes {
        id rating userRating mediaRecommendation {
"#,
    media_fields!(),
    r#"
 }
      }
    }
    streamingEpisodes { title thumbnail url site }
    externalLinks { url site type language color icon }
  }
}
"#
);

pub const STAFF: &str = concat!(
    r#"
query ($id:Int) {
  Staff(id:$id) {
    id name { userPreferred native alternative }
    image { large }
    languageV2 primaryOccupations gender age homeTown bloodType yearsActive favourites
      siteUrl isFavourite dateOfBirth { year month day }
    dateOfDeath { year month day }
    description(asHtml:false) characterMedia(sort:[POPULARITY_DESC], perPage:30) {
      edges {
        characterRole node {
"#,
    media_fields!(),
    r#"
 }
        characters {
          id name { userPreferred native }
          image { large }
          favourites
        }
      }
    }
    staffMedia(sort:[POPULARITY_DESC], type:ANIME, perPage:40) {
      edges {
        staffRole node {
"#,
    media_fields!(),
    r#"
 }
      }
    }
  }
}
"#
);

pub const USER_LISTS: &str = concat!(
    r#"
query ($userId:Int) {
  MediaListCollection(userId:$userId, type:ANIME) {
    lists {
      name isCustomList status entries {
        id status score progress updatedAt createdAt repeat notes private
          hiddenFromStatusLists customLists(asArray:true) startedAt { year month day }
        completedAt { year month day }
        score100: score(format:POINT_100) score10: score(format:POINT_10) media {
"#,
    media_fields!(),
    r#"
 }
      }
    }
  }
}
"#
);

pub const READING_LISTS: &str = concat!(
    r#"
query ($userId:Int) {
  MediaListCollection(userId:$userId, type:MANGA) {
    lists {
      name isCustomList status entries {
        id status score progress progressVolumes repeat updatedAt media {
"#,
    read_media_fields!(),
    r#"
 }
      }
    }
  }
}
"#
);

pub const READING_MEDIA: &str = concat!(
    r#"
query ($id:Int) {
  Media(id:$id, type:MANGA) {
"#,
    read_media_fields!(),
    r#"
 description(asHtml:false) favourites source siteUrl endDate { year month day }
    tags { name rank isMediaSpoiler }
    rankings { rank type year allTime }
    characters(sort:[ROLE, RELEVANCE, ID], perPage:24) {
      edges {
        role node {
          id name { userPreferred full native }
          image { large }
        }
      }
    }
    staff(sort:[RELEVANCE, ID], perPage:12) {
      edges {
        role node {
          id name { userPreferred full native }
          image { large }
        }
      }
    }
    relations {
      edges {
        relationType node {
          id type format status chapters episodes countryOfOrigin isAdult
          title { romaji english native }
          coverImage { large extraLarge }
          startDate { year month day }
        }
      }
    }
    recommendations(sort:[RATING_DESC], perPage:12) {
      nodes {
        rating mediaRecommendation {
          id type format status chapters countryOfOrigin isAdult
          title { romaji english native }
          coverImage { large extraLarge }
          startDate { year month day }
        }
      }
    }
    mediaListEntry {
      id status score progress progressVolumes repeat updatedAt
    }
  }
}
"#
);

pub const MARK_EPISODE_WATCHED: &str = r#"
query($id:Int) {
  Media(id:$id) {
    episodes mediaListEntry { progress status }
  }
}
"#;

pub const DELETE_LIST_ENTRY: &str = r#"
mutation ($id:Int) {
  DeleteMediaListEntry(id:$id) { deleted }
}
"#;

pub const THREAD: &str = r#"
query ($id:Int, $page:Int, $perPage:Int) {
  Thread(id:$id) {
    id title body(asHtml:true) replyCount viewCount likeCount isLiked isSticky isLocked
      isSubscribed siteUrl createdAt repliedAt categories { id name }
    mediaCategories {
      id title { romaji english }
      coverImage { large }
    }
    user {
      id name avatar { large }
      donatorTier options { profileColor }
    }
    replyUser {
      id name avatar { large }
      donatorTier options { profileColor }
    }
  }
  Page(page:$page, perPage:$perPage) {
    pageInfo { hasNextPage total }
    threadComments(threadId:$id) {
      id comment(asHtml:true) createdAt likeCount isLiked user {
        id name avatar { large }
        donatorTier options { profileColor }
      }
      childComments
    }
  }
}
"#;

pub const USER_PROFILE: &str = r#"
query ($n:String) {
  User(name:$n) {
    id name siteUrl createdAt donatorTier donatorBadge bannerImage isFollowing isFollower
      previousNames { name }
    about(asHtml:false) aboutHtml: about(asHtml:true) avatar { large }
    options { profileColor }
    statistics {
      anime {
        count episodesWatched minutesWatched meanScore standardDeviation genres {
          genre count }
        statuses { status count }
        formats { format count }
      }
    }
    favourites {
      anime(perPage:25) {
        nodes {
          id title { romaji english }
          coverImage { large }
        }
      }
      characters(perPage:25) {
        nodes {
          id name { userPreferred }
          image { large }
        }
      }
      staff(perPage:25) {
        nodes {
          id name { userPreferred }
          image { large }
        }
      }
      studios(perPage:25) {
        nodes { id name }
      }
    }
  }
}
"#;

pub const USER_PROFILE_COUNTS: &str = r#"
query ($id:Int!) {
  a: Page(perPage:1) {
    pageInfo { total }
    following(userId:$id) { id }
  }
  b: Page(perPage:1) {
    pageInfo { total }
    followers(userId:$id) { id }
  }
}
"#;

pub const MEDIA_CARDS: &str = r#"
query ($ids:[Int]) {
  Page(perPage:50) {
    media(id_in:$ids, type:ANIME) {
      id type title { romaji english native }
      coverImage { large extraLarge color }
      format status episodes duration genres averageScore popularity season seasonYear
        startDate { year month day }
      countryOfOrigin isAdult nextAiringEpisode { episode airingAt }
    }
  }
}
"#;

pub const USER_LIST: &str = r#"
query ($n:String) {
  MediaListCollection(userName:$n, type:ANIME) {
    user {
      id name mediaListOptions { scoreFormat }
    }
    lists {
      name isCustomList status entries {
        status score progress repeat notes updatedAt createdAt score100:
          score(format:POINT_100) startedAt { year month day }
        completedAt { year month day }
        media {
          id type title { romaji english native }
          coverImage { large extraLarge color }
          format status episodes duration genres averageScore popularity season
            seasonYear startDate { year month day }
          countryOfOrigin isAdult nextAiringEpisode { episode airingAt }
          mediaListEntry { id status score progress }
        }
      }
    }
  }
}
"#;

pub const USER_STATS: &str = r#"
query ($n:String) {
  User(name:$n) {
    id mediaListOptions { scoreFormat }
    statistics {
      anime {
        count meanScore minutesWatched scores(sort:MEAN_SCORE) { score count meanScore
          }
        lengths(sort:COUNT_DESC) { length count meanScore }
        releaseYears(sort:ID) { releaseYear count meanScore }
        startYears(sort:ID) { startYear count meanScore minutesWatched }
        countries(sort:COUNT_DESC) { country count meanScore }
        tags(limit:16, sort:COUNT_DESC) {
          tag { id name category isAdult }
          count meanScore
        }
        studios(limit:12, sort:COUNT_DESC) {
          studio { id name }
          count meanScore
        }
        voiceActors(limit:12, sort:COUNT_DESC) {
          voiceActor {
            id name { userPreferred }
            image { large }
          }
          count meanScore
        }
        staff(limit:12, sort:COUNT_DESC) {
          staff {
            id name { userPreferred }
            image { large }
            primaryOccupations
          }
          count meanScore
        }
      }
    }
  }
}
"#;

pub const USER_WRITING: &str = concat!(
    r#"
query ($id:Int) {
  r: Page(perPage:12) {
    pageInfo { total }
    reviews(userId:$id, mediaType:ANIME, sort:[CREATED_AT_DESC]) {
      id summary score rating ratingAmount userRating createdAt user {
        id name avatar { large }
        donatorTier options { profileColor }
      }
      media {
        id type format seasonYear title { romaji english native }
        coverImage { large extraLarge color }
        bannerImage
      }
      siteUrl
    }
  }
  t: Page(perPage:15) {
    pageInfo { total }
    threads(userId:$id, sort:[ID_DESC]) {
"#,
    thread_row_fields!(),
    r#"
 }
  }
  c: Page(perPage:15) {
    pageInfo { total }
    threadComments(userId:$id, sort:[ID_DESC]) {
      id comment(asHtml:false) createdAt likeCount thread { id title }
    }
  }
}
"#
);

pub const ACTIVITY_FEED: &str = r#"
query (DECL) {
  Page(page:$page, perPage:$perPage) {
    pageInfo { hasNextPage }
    activities(FILTER) {
      __typename ... on TextActivity {
        id type text(asHtml:true) createdAt likeCount isLiked replyCount user {
          id name avatar { large }
          donatorTier options { profileColor }
        }
      }
      ... on ListActivity {
        id type status progress createdAt likeCount isLiked replyCount user {
          id name avatar { large }
          donatorTier options { profileColor }
        }
        media {
          id type title { romaji english }
          coverImage { large }
        }
      }
      ... on MessageActivity {
        id type message(asHtml:true) createdAt likeCount isLiked replyCount isPrivate
          messenger {
          id name avatar { large }
          donatorTier options { profileColor }
        }
        recipient {
          id name avatar { large }
          donatorTier options { profileColor }
        }
      }
    }
  }
}
"#;

pub const ACTIVITY: &str = r#"
query ($id:Int) {
  Activity(id:$id) {
    __typename ... on TextActivity {
      id type text(asHtml:true) createdAt likeCount isLiked replyCount user {
        id name avatar { large }
        donatorTier options { profileColor }
      }
    }
    ... on ListActivity {
      id type status progress createdAt likeCount isLiked replyCount user {
        id name avatar { large }
        donatorTier options { profileColor }
      }
      media {
        id type title { romaji english }
        coverImage { large }
      }
    }
    ... on MessageActivity {
      id type message(asHtml:true) createdAt likeCount isLiked replyCount isPrivate
        messenger {
        id name avatar { large }
        donatorTier options { profileColor }
      }
      recipient {
        id name avatar { large }
        donatorTier options { profileColor }
      }
    }
  }
}
"#;

pub const ACTIVITY_REPLIES: &str = r#"
query ($id:Int) {
  Page(perPage:40) {
    activityReplies(activityId:$id) {
      id text(asHtml:true) createdAt likeCount isLiked user {
        id name avatar { large }
        donatorTier options { profileColor }
      }
    }
  }
}
"#;

pub const SAVE_TEXT_ACTIVITY: &str = r#"
mutation ($t:String) {
  SaveTextActivity(text:$t) { id text(asHtml:true) createdAt }
}
"#;

pub const SAVE_ACTIVITY_REPLY: &str = r#"
mutation ($id:Int, $t:String) {
  SaveActivityReply(activityId:$id, text:$t) { id text(asHtml:true) createdAt }
}
"#;

pub const TOGGLE_LIKE: &str = r#"
mutation ($id:Int, $t:LikeableType) {
  ToggleLikeV2(id:$id, type:$t) { __typename }
}
"#;

pub const TOGGLE_THREAD_SUBSCRIPTION: &str = r#"
mutation ($id:Int, $s:Boolean) {
  ToggleThreadSubscription(threadId:$id, subscribe:$s) { id isSubscribed }
}
"#;

pub const AIRING_SCHEDULE: &str = concat!(
    r#"
query ($start:Int, $end:Int, $page:Int) {
  Page(page:$page, perPage:50) {
    pageInfo { hasNextPage }
    airingSchedules(airingAt_greater:$start, airingAt_lesser:$end, sort:[TIME]) {
      id airingAt episode media {
"#,
    media_fields!(),
    r#"
 }
    }
  }
}
"#
);

pub const Q_MAIN: &str = concat!(
    r#"
query ($season:MediaSeason, $year:Int, $page:Int) {
  Page(page:$page, perPage:50) {
    pageInfo { hasNextPage }
    media(season:$season, seasonYear:$year, type:ANIME, isAdult:false,
      sort:[POPULARITY_DESC]) {
"#,
    media_fields!(),
    r#"
 hashtag externalLinks { site url type icon color language }
    }
  }
}
"#
);

pub const Q_LEFT: &str = concat!(
    r#"
query ($after:FuzzyDateInt, $before:FuzzyDateInt, $page:Int) {
  Page(page:$page, perPage:50) {
    pageInfo { hasNextPage }
    media(type:ANIME, isAdult:false, status:RELEASING, startDate_greater:$after,
      startDate_lesser:$before, format_in:[TV, TV_SHORT, ONA], sort:[POPULARITY_DESC]) {
"#,
    media_fields!(),
    r#"
 hashtag externalLinks { site url type icon color language }
    }
  }
}
"#
);

pub const RELATIONS_BATCH: &str = r#"
query ($ids:[Int]) {
  Page(perPage:25) {
    media(id_in:$ids) {
      id type format status episodes duration isAdult title { romaji english native }
      coverImage { large color }
      startDate { year month day }
      season seasonYear nextAiringEpisode { episode airingAt }
      relations {
        edges {
          relationType(version:2) node {
            id type format status episodes duration isAdult title { romaji english
              native }
            coverImage { large color }
            startDate { year month day }
            season seasonYear nextAiringEpisode { episode airingAt }
          }
        }
      }
    }
  }
}
"#;

pub const CHARACTER: &str = concat!(
    r#"
query ($id:Int) {
  Character(id:$id) {
    id name {
      userPreferred native full alternative alternativeSpoiler
    }
    image { large }
    description(asHtml:false) gender age bloodType dateOfBirth { year month day }
    favourites isFavourite siteUrl media(sort:[POPULARITY_DESC], type:ANIME, perPage:40) {
      edges {
        characterRole voiceActorRoles(sort:[RELEVANCE, ID]) {
          roleNotes dubGroup voiceActor {
            id name { userPreferred native }
            image { large }
            languageV2
          }
        }
        node {
"#,
    media_fields!(),
    r#"
 }
      }
    }
  }
}
"#
);

pub const STUDIO: &str = concat!(
    r#"
query ($id:Int, $page:Int) {
  Studio(id:$id) {
    id name isAnimationStudio favourites isFavourite siteUrl media(ARGS) {
      pageInfo { hasNextPage total }
      edges {
        isMainStudio node {
"#,
    media_fields!(),
    r#"
 }
      }
    }
  }
}
"#
);

pub const BIRTHDAYS: &str = r#"
query {
  chars: Page(perPage:24) {
    characters(isBirthday:true, sort:[FAVOURITES_DESC]) {
      id name { userPreferred native }
      image { large }
      favourites media(perPage:1, sort:[POPULARITY_DESC]) {
        nodes {
          id type title { romaji english }
        }
      }
    }
  }
  folks: Page(perPage:24) {
    staff(isBirthday:true, sort:[FAVOURITES_DESC]) {
      id name { userPreferred native }
      image { large }
      favourites primaryOccupations languageV2 age
    }
  }
}
"#;

/// Everybody who made a title, a hundred at most.
pub const CREW: &str = r#"
query ($id:Int) {
  Media(id:$id, type:ANIME) {
    a: staff(sort:[RELEVANCE, ID], page:1, perPage:25) { edges { role node { id name { userPreferred } } } }
    b: staff(sort:[RELEVANCE, ID], page:2, perPage:25) { edges { role node { id name { userPreferred } } } }
    c: staff(sort:[RELEVANCE, ID], page:3, perPage:25) { edges { role node { id name { userPreferred } } } }
    d: staff(sort:[RELEVANCE, ID], page:4, perPage:25) { edges { role node { id name { userPreferred } } } }
  }
}
"#;

/// Everything that goes by a name, in one request.
pub const BY_NAME: &str = concat!(
    r#"
query ($q:String) {
  titles: Page(perPage:8) {
    media(search:$q, type:ANIME, isAdult:false, sort:[SEARCH_MATCH]) {
      synonyms
"#,
    media_fields!(),
    r#"
    }
  }
  chars: Page(perPage:4) {
    characters(search:$q, sort:[SEARCH_MATCH]) {
      id name { userPreferred native alternative }
      image { large }
      favourites media(perPage:1, type:ANIME, sort:[POPULARITY_DESC]) {
        nodes {
          id type title { romaji english }
        }
      }
    }
  }
  folks: Page(perPage:4) {
    staff(search:$q, sort:[SEARCH_MATCH]) {
      id name { userPreferred native alternative }
      image { large }
      favourites primaryOccupations languageV2
    }
  }
  houses: Page(perPage:3) {
    studios(search:$q, sort:[SEARCH_MATCH]) { id name isAnimationStudio favourites }
  }
}
"#
);

pub const RENDER_MARKDOWN: &str = r#"
query ($md:String!) {
  Markdown(markdown:$md) { html }
}
"#;

pub const TOGGLE_FOLLOW: &str = r#"
mutation ($id:Int) {
  ToggleFollow(userId:$id) { id name isFollowing isFollower }
}
"#;

pub const FOLLOWS: &str = r#"
query ($id:Int!, $page:Int) {
  Page(page:$page, perPage:50) {
    pageInfo { hasNextPage total }
    FIELD(userId:$id, sort:[USERNAME]) {
      id name avatar { large }
      bannerImage donatorTier isFollowing isFollower options { profileColor }
      statistics {
        anime { count meanScore minutesWatched }
      }
    }
  }
}
"#;

pub const ENTRY_ECHO_FIELDS: &str = r#"
id status score progress repeat notes private hiddenFromStatusLists customLists(asArray:true)
  advancedScores updatedAt createdAt startedAt { year month day }
completedAt { year month day }
"#;

pub const NOTIFICATION_SELECTION_FIELDS: &str = r#"
__typename ... on AiringNotification {
  id type episode contexts createdAt media {
    id type title { romaji english }
    coverImage { large color }
  }
}
... on FollowingNotification {
  id type context createdAt user {
    id name avatar { large }
    donatorTier options { profileColor }
  }
}
... on ActivityMessageNotification {
  id type context createdAt activityId user {
    id name avatar { large }
    donatorTier options { profileColor }
  }
}
... on ActivityMentionNotification {
  id type context createdAt activityId user {
    id name avatar { large }
    donatorTier options { profileColor }
  }
}
... on ActivityReplyNotification {
  id type context createdAt activityId user {
    id name avatar { large }
    donatorTier options { profileColor }
  }
}
... on ActivityReplySubscribedNotification {
  id type context createdAt activityId user {
    id name avatar { large }
    donatorTier options { profileColor }
  }
}
... on ActivityLikeNotification {
  id type context createdAt activityId user {
    id name avatar { large }
    donatorTier options { profileColor }
  }
}
... on ActivityReplyLikeNotification {
  id type context createdAt activityId user {
    id name avatar { large }
    donatorTier options { profileColor }
  }
}
... on ThreadCommentMentionNotification {
  id type context createdAt thread { id title }
  user {
    id name avatar { large }
    donatorTier options { profileColor }
  }
}
... on ThreadCommentReplyNotification {
  id type context createdAt thread { id title }
  user {
    id name avatar { large }
    donatorTier options { profileColor }
  }
}
... on ThreadCommentSubscribedNotification {
  id type context createdAt thread { id title }
  user {
    id name avatar { large }
    donatorTier options { profileColor }
  }
}
... on ThreadCommentLikeNotification {
  id type context createdAt thread { id title }
  user {
    id name avatar { large }
    donatorTier options { profileColor }
  }
}
... on ThreadLikeNotification {
  id type context createdAt thread { id title }
  user {
    id name avatar { large }
    donatorTier options { profileColor }
  }
}
... on RelatedMediaAdditionNotification {
  id type context createdAt media {
    id type title { romaji english }
    coverImage { large color }
  }
}
... on MediaDataChangeNotification {
  id type context createdAt reason media {
    id type title { romaji english }
    coverImage { large color }
  }
}
... on MediaMergeNotification {
  id type context createdAt reason deletedMediaTitles media {
    id type title { romaji english }
    coverImage { large color }
  }
}
... on MediaDeletionNotification { id type context createdAt reason deletedMediaTitle }
"#;
