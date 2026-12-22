/** Installed project onboarding using only the public, synthetic-session assignment API.
 * Paths are synthetic DB values, never filesystem paths to inspect or create.
 */
export const PROJECTS = ['/release-browser-fixture/alpha', '/release-browser-fixture/beta'];
export const ONBOARDING_CHECKS = ['projects_empty_onboarding', 'projects_single_listed',
  'projects_multiple_listed', 'project_page_reload'];
function requireValue(value) { if (!value) throw new Error('onboarding check failed'); }
export function validateProjects(rows, expected) {
  requireValue(Array.isArray(rows) && rows.length === expected.length &&
    rows.every(row => row && typeof row.project_path === 'string'));
  const actual = rows.map(row => row.project_path);
  requireValue(new Set(actual).size === actual.length &&
    JSON.stringify([...actual].sort()) === JSON.stringify([...expected].sort()));
  return actual;
}
export function projectPageUrl(base, project) {
  return `${base}/projects/${encodeURIComponent(project)}`;
}
export function projectPageMatches(raw, base, project) {
  try {
    const url = new URL(raw);
    return url.origin === base && url.pathname === new URL(projectPageUrl(base, project)).pathname &&
      !url.username && !url.password && !url.hash && !url.search;
  } catch { return false; }
}
export async function onboardingChecks(page, spec, helpers) {
  const { ownedHttp, waitFor, stage } = helpers;
  const base = `http://127.0.0.1:${spec.ports[2]}`;
  const rows = () => ownedHttp(spec.ports[1], '/api/projects').then(JSON.parse);
  const listed = page.locator('[data-slot="projects-list"] [data-slot="project-row"]');
  const heading = page.locator('[data-slot="project-detail-path"]');
  async function gotoProjects() {
    const response = await page.goto(`${base}/projects`, { waitUntil: 'domcontentloaded' });
    const actual = new URL(page.url());
    requireValue(response?.status() === 200 && actual.origin === base && actual.pathname === '/projects');
  }
  async function showsList(project) {
    await waitFor(async () => await listed.count() === 1 &&
      await listed.first().getAttribute('aria-label') === project);
    requireValue(await page.locator('[data-slot="projects-error"]').count() === 0);
  }
  async function showsProject(project) {
    await waitFor(async () => projectPageMatches(page.url(), base, project) &&
      await heading.count() === 1 && (await heading.innerText()).trim() === project);
  }
  async function assign(project) {
    const value = JSON.parse(await ownedHttp(spec.ports[1], `/api/sessions/${spec.session}/project`,
      JSON.stringify({ project_path: project }), spec.session, 'PATCH'));
    requireValue(value.session_id === spec.session && value.project_path === project &&
      value.project_resolution === 'operator');
  }
  stage('BROWSER_ONBOARDING_EMPTY');
  validateProjects(await rows(), []);
  await gotoProjects();
  await page.getByRole('heading', { name: 'No projects captured yet', exact: true }).waitFor();
  requireValue(await listed.count() === 0);
  stage('BROWSER_ONBOARDING_SINGLE');
  await assign(PROJECTS[1]);
  validateProjects(await rows(), [PROJECTS[1]]);
  await gotoProjects();
  await showsList(PROJECTS[1]);
  stage('BROWSER_ONBOARDING_MULTIPLE');
  await assign(PROJECTS[0]);
  await assign(PROJECTS[1]);
  const order = validateProjects(await rows(), PROJECTS);
  requireValue(order[0] === PROJECTS[1]);
  await gotoProjects();
  await showsList(PROJECTS[1]);
  await waitFor(async () => (await page.locator('[data-slot="projects-empty-hidden-note"]').innerText())
    .startsWith('1 empty project hidden'));
  stage('BROWSER_ONBOARDING_EXPLICIT');
  const opened = await page.goto(projectPageUrl(base, PROJECTS[1]), { waitUntil: 'domcontentloaded' });
  requireValue(opened?.status() === 200);
  await showsProject(PROJECTS[1]);
  const response = await page.reload({ waitUntil: 'domcontentloaded' });
  requireValue(response?.status() === 200);
  await showsProject(PROJECTS[1]);
  await page.goBack({ waitUntil: 'domcontentloaded' });
  await showsList(PROJECTS[1]);
}
