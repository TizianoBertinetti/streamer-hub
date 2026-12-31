/** Una plata en dólares, con coma. Lo que no llega a un centavo se dice con palabras. */
export function dolares(n) {
  if (n > 0 && n < 0.01) return "menos de US$ 0,01";
  return `US$ ${n.toLocaleString("es-AR", { minimumFractionDigits: 2, maximumFractionDigits: 2 })}`;
}
