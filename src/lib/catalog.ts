import {
  ShoppingBasket,
  Car,
  Gamepad2,
  Repeat,
  ShoppingBag,
  Home,
  Ellipsis,
  Briefcase,
  Gift,
  TrendingUp,
  PiggyBank,
  HeartPulse,
  Utensils,
  Landmark,
  Banknote,
  Undo2,
  type LucideIcon,
} from "lucide-react";

export interface Category {
  id: string;
  label: string;
  color: string;
  icon: LucideIcon;
}

export const EXPENSE_CATEGORIES: Category[] = [
  { id: "alimentation", label: "Alimentation", color: "var(--cat-2)", icon: ShoppingBasket },
  { id: "restaurants", label: "Restaurants", color: "var(--cat-7)", icon: Utensils },
  { id: "transport", label: "Transport", color: "var(--cat-3)", icon: Car },
  { id: "loisirs", label: "Loisirs", color: "var(--cat-4)", icon: Gamepad2 },
  { id: "abonnements", label: "Abonnements", color: "var(--cat-5)", icon: Repeat },
  { id: "achats", label: "Achats", color: "var(--cat-6)", icon: ShoppingBag },
  { id: "logement", label: "Logement", color: "var(--cat-1)", icon: Home },
  { id: "sante", label: "Santé", color: "var(--cat-8)", icon: HeartPulse },
  { id: "banque", label: "Banque & frais", color: "var(--cat-other)", icon: Landmark },
  { id: "especes", label: "Retraits d'espèces", color: "var(--cat-other)", icon: Banknote },
  { id: "autres", label: "Autres", color: "var(--cat-other)", icon: Ellipsis },
];

export const INCOME_CATEGORIES: Category[] = [
  { id: "salaire", label: "Salaire", color: "var(--cat-1)", icon: Briefcase },
  { id: "business", label: "Business", color: "var(--cat-2)", icon: TrendingUp },
  { id: "cadeau", label: "Cadeau", color: "var(--cat-3)", icon: Gift },
  { id: "remboursement", label: "Remboursement", color: "var(--cat-4)", icon: Undo2 },
  { id: "autres-revenus", label: "Autres", color: "var(--cat-other)", icon: Ellipsis },
];

export const SAVING_CATEGORY: Category = { id: "epargne", label: "Épargne", color: "var(--cat-3)", icon: PiggyBank };

const ALL = [...EXPENSE_CATEGORIES, ...INCOME_CATEGORIES, SAVING_CATEGORY];
export function category(id: string): Category {
  return (
    ALL.find((c) => c.id === id) ?? {
      id,
      label: id.charAt(0).toUpperCase() + id.slice(1),
      color: "var(--cat-other)",
      icon: Ellipsis,
    }
  );
}

export const EVENT_CATEGORIES = [
  { id: "perso", label: "Personnel", color: "var(--cat-1)" },
  { id: "travail", label: "Travail", color: "var(--cat-3)" },
  { id: "business", label: "Business", color: "var(--cat-4)" },
  { id: "sante", label: "Santé & sport", color: "var(--cat-6)" },
  { id: "social", label: "Social", color: "var(--cat-5)" },
  { id: "important", label: "Important", color: "var(--cat-8)" },
];
/** Événements importés de Google Agenda (non sélectionnable à la création). */
export const GOOGLE_CATEGORY = { id: "google", label: "Google Agenda", color: "var(--cat-7)" };
export const eventColor = (id: string) => (id === "google" ? GOOGLE_CATEGORY.color : EVENT_CATEGORIES.find((c) => c.id === id)?.color ?? "var(--cat-other)");

/** Phrases originales, une par jour (cycle sur l'année). */
export const QUOTES = [
  "Un petit pas chaque jour finit par tracer un chemin.",
  "La régularité bat l'intensité.",
  "Fais aujourd'hui ce que ton futur toi te remerciera d'avoir commencé.",
  "La clarté vient en avançant, pas en attendant.",
  "Concentre-toi sur ce que tu contrôles, laisse le reste passer.",
  "Chaque décision simple libère de l'énergie pour les décisions importantes.",
  "Tu n'as pas besoin d'être prêt, tu as besoin de commencer.",
  "La discipline, c'est se souvenir de ce que l'on veut vraiment.",
  "Mieux vaut fait que parfait.",
  "Ce qui se mesure s'améliore.",
  "Protège ton attention comme ton bien le plus précieux.",
  "Les grandes réussites sont faites de journées ordinaires bien remplies.",
  "Un objectif sans plan reste un souhait.",
  "Ralentir pour réfléchir, c'est souvent aller plus vite.",
  "Aujourd'hui compte. Fais-le compter.",
  "Ton rythme est le bon tant que tu avances.",
  "Simplifie, puis simplifie encore.",
  "La confiance se construit en tenant les promesses faites à soi-même.",
  "Chaque erreur est une donnée, pas un verdict.",
  "Commence par la tâche que tu repousses depuis trop longtemps.",
  "L'élan se crée en bougeant.",
  "Investis dans ce qui grandit avec le temps : tes compétences, ta santé, tes relations.",
  "Sois patient avec les résultats, exigeant avec les efforts.",
  "Une heure de concentration vaut une journée de dispersion.",
  "Ce n'est pas la vitesse qui compte, c'est la direction.",
  "Les habitudes d'aujourd'hui dessinent la personne de demain.",
  "Fais moins, mais fais-le mieux.",
  "Tu es plus proche que tu ne le penses.",
  "L'énergie suit l'attention.",
  "Prends soin de toi : c'est toi qui fais tourner tout le reste.",
  "Ose demander, au pire la réponse est non.",
  "Termine ce que tu commences, même en petit.",
  "Le calme est une compétence.",
  "Avance avec intention, pas par habitude.",
  "La meilleure période pour agir, c'est maintenant.",
  "Garde le cap, ajuste les voiles.",
  "Chaque jour est une nouvelle version possible de toi.",
  "Le progrès aime la constance.",
  "Choisis tes priorités, sinon d'autres les choisiront pour toi.",
  "Une bonne journée commence par une intention claire.",
];
export function dailyQuote(d = new Date()): string {
  const start = new Date(d.getFullYear(), 0, 0);
  const day = Math.floor((d.getTime() - start.getTime()) / 86400000);
  return QUOTES[(day + d.getFullYear()) % QUOTES.length];
}
